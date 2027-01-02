//! The fleet of one run in simulated time: its machines, their terminals and
//! document, who watches which terminal, and the log a score is made from.
//! `host.rs` speaks herdr-core's protocol for it.
use super::{
    agent::{Agent, News},
    fleet::{AgentSpec, FleetSpec, Happened, HostSpec, Phase},
};
use base64::Engine as _;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// The document the official app and yebisu keep spaces and tabs in.
pub(super) const DOCUMENT: &str = "herdr-app";
const HOME: &str = "/home/owner";

/// One line of the run's log: when, which agent, what.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct Entry {
    pub(crate) at: f64,
    pub(crate) host: String,
    pub(crate) agent: String,
    #[serde(flatten)]
    pub(crate) what: Happened,
}

/// What the app's terminal column showed from `at` on: the host and the
/// terminals drawn side by side. Truth for the score, never for the person.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub(crate) struct Shown {
    pub(crate) at: f64,
    pub(crate) host: String,
    pub(crate) terminals: Vec<String>,
}

/// A channel of a connection that shows a terminal.
#[derive(Debug)]
struct Viewer {
    address: String,
    output: String,
}

pub(super) struct Machine {
    pub(super) name: String,
    pub(super) rtt: Duration,
    agents: BTreeMap<String, Agent>,
    /// Living terminals in the order they were made.
    order: Vec<String>,
    /// Terminals made so far: an address never comes back.
    made: usize,
    ended: BTreeSet<String>,
    folders: BTreeMap<String, String>,
    labels: BTreeMap<String, Value>,
    viewers: BTreeMap<u64, Viewer>,
    pub(super) document: Value,
    version: u64,
    /// The events so far, as `type` and `data` of the wire.
    pub(super) events: Vec<Value>,
    down: Vec<(f64, f64)>,
    /// It tells of no change by itself: only its lists do.
    hushed: bool,
    news: Vec<Entry>,
}

struct State {
    start: Instant,
    machines: BTreeMap<String, Machine>,
    /// The hosts in the order of the fleet.
    hosts: Vec<String>,
    shown: Vec<Shown>,
    /// What the app's status line said about keys and links, with the second.
    said: Vec<(f64, String)>,
    next_viewer: u64,
}

/// The fleet of one run, shared by every connection to it.
#[derive(Clone)]
pub(crate) struct World(Arc<Mutex<State>>);

/// What the terminal of `address` is, as text for the wire.
pub(super) fn refusal(kind: &str, message: &str) -> Value {
    json!({"code": -32000, "message": message, "data": {"kind": kind}})
}

/// The address of the `serial`th terminal (from 1) of a host.
pub(crate) fn address(serial: usize) -> String {
    format!("t{serial}")
}

impl Machine {
    fn new(spec: &HostSpec) -> Self {
        let mut machine = Self {
            name: spec.name.clone(),
            rtt: Duration::from_millis(spec.rtt_ms),
            agents: BTreeMap::new(),
            order: Vec::new(),
            made: 0,
            ended: BTreeSet::new(),
            folders: BTreeMap::new(),
            labels: BTreeMap::new(),
            viewers: BTreeMap::new(),
            document: Value::Null,
            version: 1,
            events: Vec::new(),
            down: spec.down.clone(),
            hushed: false,
            news: Vec::new(),
        };
        let mut spaces = Vec::new();
        for (s, space) in spec.spaces.iter().enumerate() {
            let mut tabs = Vec::new();
            for (t, agents) in space.tabs.iter().enumerate() {
                let id = format!("tb{:030}", s * 100 + t + 1);
                let mut blocks = Vec::new();
                for agent in agents {
                    let address = machine.add(agent.clone(), &space.folder, 0.0);
                    blocks.push(
                        json!({"id": format!("p{:031}", machine.made), "type": "block",
                        "content": {"terminal": address}}),
                    );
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

    fn add(&mut self, spec: AgentSpec, folder: &str, now: f64) -> String {
        self.made += 1;
        let address = address(self.made);
        let mut news = Vec::new();
        let agent = Agent::new(spec, folder, now, &mut news);
        self.order.push(address.clone());
        self.folders.insert(address.clone(), folder.to_owned());
        self.agents.insert(address.clone(), agent);
        self.record(&address, news);
        address
    }

    fn record(&mut self, address: &str, news: News) {
        for (at, what) in news {
            self.news.push(Entry {
                at,
                host: self.name.clone(),
                agent: address.to_owned(),
                what,
            });
        }
    }

    /// Moves every agent to `now` and hands their output to the viewers.
    fn advance(&mut self, now: f64) {
        let order = std::mem::take(&mut self.order);
        for address in &order {
            self.work(address, |agent, news| agent.advance(now, news));
        }
        self.order = order;
    }

    fn work<R>(
        &mut self,
        address: &str,
        act: impl FnOnce(&mut Agent, &mut News) -> R,
    ) -> Option<R> {
        let mut news = Vec::new();
        let agent = self.agents.get_mut(address)?;
        let result = act(agent, &mut news);
        let output = agent.take_output();
        if !output.is_empty() {
            for viewer in self.viewers.values_mut().filter(|v| v.address == address) {
                viewer.output.push_str(&output);
            }
        }
        if !news.is_empty() && !self.hushed {
            let status = agent.status();
            self.events
                .push(json!({"type": "status", "terminal": address,
                "data": {"reported": status.is_some(), "status": status}}));
        }
        self.record(address, news);
        Some(result)
    }

    pub(super) fn is_down(&self, now: f64) -> bool {
        self.down
            .iter()
            .any(|(from, until)| (*from..*until).contains(&now))
    }

    fn terminal(&self, address: &str) -> Option<Value> {
        let agent = self.agents.get(address)?;
        let shell = agent.spec.app.is_empty();
        let command = if shell { "zsh" } else { &agent.spec.app };
        let folder = self.folders.get(address).map_or(HOME, String::as_str);
        let (cols, rows) = agent.size();
        let title = if shell { command } else { &agent.spec.title };
        let mut terminal = json!({"address": address,
            "labels": self.labels.get(address).cloned().unwrap_or_else(|| json!({})),
            "argv": [command], "cwd": folder, "state": "live", "created_ms": 1, "keep": true,
            "pid": 100, "screen": "", "cols": cols, "rows": rows, "title": title,
            "foreground": {"argv": [command], "cwd": folder, "name": command, "pid": 101}});
        if let Some(status) = agent.status() {
            terminal["status"] = status;
        }
        Some(terminal)
    }

    pub(super) fn list(&self) -> Vec<Value> {
        self.order.iter().filter_map(|a| self.terminal(a)).collect()
    }

    /// Keys from the app for the terminal at `address`.
    pub(super) fn input(&mut self, address: &str, bytes: &[u8], now: f64) {
        self.work(address, |agent, news| agent.input(bytes, now, news));
    }

    pub(super) fn resize(&mut self, address: &str, size: (u16, u16)) {
        self.work(address, |agent, _| agent.resize(size));
    }

    /// Shows a terminal to a new viewer: the terminal and its first paint.
    fn attach(&mut self, params: &Value, viewer: u64) -> Result<(Value, String), Value> {
        let address = params["terminal"].as_str().unwrap_or_default();
        if !self.agents.contains_key(address) {
            // A core refuses a program that ended as `finished`, which costs
            // the app one pane; an address it never had ends the connection.
            let kind = if self.ended.contains(address) {
                "finished"
            } else {
                "not_found"
            };
            return Err(refusal(kind, &format!("no terminal {address}")));
        }
        let cells = |name: &str| params[name].as_u64().unwrap_or(0).min(1000) as u16;
        if params["observe"] != json!(true) {
            self.resize(address, (cells("cols"), cells("rows")));
        }
        let history = params["history"].as_u64().unwrap_or(0) > 0;
        let paint = self
            .work(address, |agent, _| agent.paint(history))
            .unwrap_or_default();
        let (address, output) = (address.to_owned(), String::new());
        let terminal = self.terminal(&address).unwrap_or_default();
        self.viewers.insert(viewer, Viewer { address, output });
        Ok((terminal, paint))
    }

    pub(super) fn detach(&mut self, viewer: u64) {
        let Some(gone) = self.viewers.remove(&viewer) else {
            return;
        };
        if !self.viewers.values().any(|v| v.address == gone.address)
            && let Some(agent) = self.agents.get_mut(&gone.address)
        {
            agent.unwatch();
        }
    }

    /// What `viewer` has not seen yet; `None` once its terminal is gone.
    pub(super) fn output(&mut self, viewer: u64) -> Option<String> {
        let viewer = self.viewers.get_mut(&viewer)?;
        let output = std::mem::take(&mut viewer.output);
        self.agents.contains_key(&viewer.address).then_some(output)
    }

    pub(super) fn call(&mut self, method: &str, params: &Value, now: f64) -> Result<Value, Value> {
        let named = params["terminal"].as_str().unwrap_or_default();
        let unknown = || refusal("not_found", &format!("no terminal {named}"));
        match method {
            "terminal.list" => Ok(json!({"terminals": self.list()})),
            "terminal.get" => self.terminal(named).ok_or_else(unknown),
            "terminal.run" => {
                let app = params["argv"][0].as_str().unwrap_or_default();
                let app = app.rsplit('/').next().unwrap_or_default();
                let agent = matches!(app, "claude" | "codex" | "gemini");
                let app = if agent { app } else { "" };
                let folder = params["cwd"].as_str().filter(|cwd| !cwd.is_empty());
                let spec = AgentSpec {
                    app: app.into(),
                    ..AgentSpec::default()
                };
                let address = self.add(spec, folder.unwrap_or(HOME), now);
                self.labels
                    .insert(address.clone(), params["labels"].clone());
                self.work(&address, |shell, news| {
                    news.push((now, Happened::Opened));
                    if agent {
                        shell.greet();
                        news.push((now, Happened::Started { app: app.into() }));
                    }
                });
                Ok(self.terminal(&address).unwrap_or_default())
            }
            "terminal.kill" => {
                let mut ended = self.terminal(named).ok_or_else(unknown)?;
                ended["state"] = json!("finished");
                self.record(named, vec![(now, Happened::Closed)]);
                self.agents.remove(named);
                self.order.retain(|a| a != named);
                self.ended.insert(named.to_owned());
                Ok(ended)
            }
            "terminal.put" => {
                if !self.agents.contains_key(named) {
                    return Err(unknown());
                }
                let name = params["name"].as_str().unwrap_or("image.png");
                let data = params["data"].as_str().unwrap_or_default();
                let bytes = base64::engine::general_purpose::STANDARD.decode(data);
                let bytes = bytes.map_err(|e| refusal("invalid", &e.to_string()))?.len();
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
                self.events.push(json!({"type": "doc",
                    "data": {"name": DOCUMENT, "version": self.version}}));
                Ok(json!({"version": self.version}))
            }
            _ => Ok(json!({})),
        }
    }
}

impl World {
    pub(crate) fn new(spec: &FleetSpec) -> Self {
        let machine = |host: &HostSpec| (host.name.clone(), Machine::new(host));
        Self(Arc::new(Mutex::new(State {
            start: Instant::now(),
            machines: spec.hosts.iter().map(machine).collect(),
            hosts: spec.hosts.iter().map(|host| host.name.clone()).collect(),
            shown: Vec::new(),
            said: Vec::new(),
            next_viewer: 0,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Simulated seconds since the fleet was made.
    pub(crate) fn now(&self) -> f64 {
        self.lock().start.elapsed().as_secs_f64()
    }

    /// The app lists the whole fleet: every `Step::Hold` ends now.
    pub(crate) fn begin(&self) {
        let mut state = self.lock();
        let now = state.start.elapsed().as_secs_f64();
        for machine in state.machines.values_mut() {
            for address in machine.order.clone() {
                machine.work(&address, |agent, news| agent.begin(now, news));
            }
        }
    }

    /// Moves `host` to now and gives `work` its machine.
    pub(super) fn with<R>(
        &self,
        host: &str,
        work: impl FnOnce(&mut Machine, f64) -> R,
    ) -> Option<R> {
        let mut state = self.lock();
        let now = state.start.elapsed().as_secs_f64();
        let machine = state.machines.get_mut(host)?;
        machine.advance(now);
        Some(work(machine, now))
    }

    /// Everything that happened up to now, in the order it happened, also on
    /// hosts nobody was connected to.
    pub(crate) fn log(&self) -> Vec<Entry> {
        let hosts = self.lock().hosts.clone();
        let of = |host: &String| self.with(host, |machine, _| machine.news.clone());
        let mut log: Vec<Entry> = hosts.iter().filter_map(of).flatten().collect();
        log.sort_by(|a, b| a.at.total_cmp(&b.at));
        log
    }

    /// Looks at one agent, named by host and terminal address.
    pub(crate) fn agent<R>(
        &self,
        host: &str,
        address: &str,
        look: impl FnOnce(&Agent) -> R,
    ) -> Option<R> {
        self.with(host, |machine, _| machine.agents.get(address).map(look))?
    }

    /// Every living terminal as (host, address, phase), in the hosts' order.
    pub(crate) fn terminals(&self) -> Vec<(String, String, Phase)> {
        let hosts = self.lock().hosts.clone();
        let of = |host: &String| {
            self.with(host, |machine, _| {
                let entry = |address: &String| {
                    let phase = machine.agents.get(address)?.phase();
                    Some((host.clone(), address.clone(), phase))
                };
                machine.order.iter().filter_map(entry).collect::<Vec<_>>()
            })
        };
        hosts.iter().filter_map(of).flatten().collect()
    }

    /// Text left in an input line, by host and address.
    pub(crate) fn unsent(&self) -> Vec<(String, String, String)> {
        let mut found = self.terminals();
        found.retain(|(host, address, _)| {
            self.agent(host, address, |a| !a.unsent().is_empty()) == Some(true)
        });
        let text = |host: &str, address: &str| self.agent(host, address, |a| a.unsent().to_owned());
        let with = |(host, address, _): (String, String, Phase)| {
            let text = text(&host, &address).unwrap_or_default();
            (host, address, text)
        };
        found.into_iter().map(with).collect()
    }

    /// The `herdr-app` document of `host`: its spaces and their tabs.
    pub(crate) fn document(&self, host: &str) -> Value {
        self.with(host, |machine, _| machine.document.clone())
            .unwrap_or_default()
    }

    /// Notes what the terminal column shows; the same again adds nothing.
    pub(crate) fn shows(&self, host: &str, terminals: Vec<String>) {
        let mut state = self.lock();
        let at = state.start.elapsed().as_secs_f64();
        let last = state.shown.last();
        if last.is_none_or(|last| last.host != host || last.terminals != terminals) {
            let host = host.to_owned();
            state.shown.push(Shown {
                at,
                host,
                terminals,
            });
        }
    }

    pub(crate) fn shown(&self) -> Vec<Shown> {
        self.lock().shown.clone()
    }

    /// Notes the app's status line: it names the host of a link it opened,
    /// which nothing else tells outside GPUI's own platform.
    pub(crate) fn says(&self, text: &str) {
        let mut state = self.lock();
        let at = state.start.elapsed().as_secs_f64();
        if state.said.last().is_none_or(|(_, last)| last != text) {
            state.said.push((at, text.to_owned()));
        }
    }

    pub(crate) fn said(&self) -> Vec<(f64, String)> {
        self.lock().said.clone()
    }

    /// How often a terminal was attached to so far, to show or to read it.
    pub(crate) fn attached(&self) -> u64 {
        self.lock().next_viewer
    }

    /// Types to an agent at its own machine, past the app.
    pub(crate) fn type_to(&self, host: &str, address: &str, bytes: &[u8]) {
        self.with(host, |machine, now| machine.input(address, bytes, now));
    }

    /// Keys from another device, straight into a terminal.
    pub(crate) fn type_at(&self, host: &str, address: &str, keys: &str) {
        self.type_to(host, address, keys.as_bytes());
    }

    /// Ends a terminal at its own machine, past the app.
    pub(crate) fn close(&self, host: &str, address: &str) {
        self.with(host, |machine, now| {
            machine.call("terminal.kill", &json!({"terminal": address}), now)
        });
    }

    /// Takes `host` off the network now, or brings it back.
    pub(crate) fn set_down(&self, host: &str, down: bool) {
        self.with(host, |machine, now| {
            machine.down.retain(|(_, until)| *until <= now);
            if down {
                machine.down.push((now, f64::MAX));
            }
        });
    }

    /// Whether `host` keeps its changes to itself until it is asked for a list.
    #[allow(
        dead_code,
        reason = "a laboratory without its own tests asks nobody to"
    )]
    pub(crate) fn hush(&self, host: &str, hushed: bool) {
        self.with(host, |machine, _| machine.hushed = hushed);
    }

    /// Whether `host` refuses connections now; an unknown one always does.
    pub(super) fn is_down(&self, host: &str) -> bool {
        self.with(host, |machine, now| machine.is_down(now))
            .unwrap_or(true)
    }

    pub(super) fn attach(&self, host: &str, params: &Value) -> Result<(u64, Value, String), Value> {
        let viewer = {
            let mut state = self.lock();
            state.next_viewer += 1;
            state.next_viewer
        };
        self.with(host, |machine, _| machine.attach(params, viewer))
            .unwrap_or_else(|| Err(refusal("unavailable", "the host is gone")))
            .map(|(terminal, paint)| (viewer, terminal, paint))
    }
}

#[path = "world_tests.rs"]
mod tests;
