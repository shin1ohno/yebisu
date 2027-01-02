//! A hub and its satellites as real processes, with a way between them that a
//! test can cut, and agents that ask through the real hook.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

pub mod lab;
pub mod raw;
pub mod way;

use crate::{
    hook_support::{Hook, Left, agent::Agent},
    http_support::{Client, Phone, device::link},
    program_support::{Host, Running},
};
use serde_json::{Value, json};
use std::{
    net::{SocketAddr, TcpListener},
    path::Path,
    process::Stdio,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};
use way::Way;
use yebisu_bell_core::{
    answer::Answer,
    card::Card,
    id::{HostId, QuestionId},
};

pub const PROGRAM: &str = env!("CARGO_BIN_EXE_yebisu-bell");
/// Far more than anything here takes, also on a busy machine.
pub const LIMIT: Duration = Duration::from_secs(30);

/// An agent waits for as long as its question is open.
const PATIENT: Duration = Duration::from_secs(600);

/// An address that nobody has now. The ports that the system picks by itself are
/// no use: it gives them to outgoing connections as well, of which the tests
/// beside this one make many, and a program that starts later finds its own
/// taken. So these are below that range, and other ones for each test process.
pub fn free_port() -> SocketAddr {
    const EACH: u32 = 32;
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let first = 20_000 + std::process::id() % 375 * EACH;
    for _ in 0..EACH {
        let port = first + NEXT.fetch_add(1, Ordering::Relaxed) % EACH;
        let address = SocketAddr::from(([127, 0, 0, 1], u16::try_from(port).unwrap()));
        if TcpListener::bind(address).is_ok() {
            return address;
        }
    }
    panic!("no free port");
}

/// One host: its state directory and its running program.
pub struct Site {
    pub host: Host,
    pub running: Option<Running>,
}

impl Site {
    pub fn new(config: &str) -> Self {
        Self {
            host: Host::new(config),
            running: None,
        }
    }

    pub fn started(config: &str) -> Self {
        let mut site = Self::new(config);
        site.start();
        site
    }

    pub fn start(&mut self) {
        self.running = Some(self.host.serve());
    }

    /// Ends the program and waits until it is gone.
    pub fn stop(&mut self, signal: &str) {
        let running = self.running.take().unwrap();
        running.signal(signal);
        running.ended();
    }

    pub fn id(&self) -> HostId {
        let (status, _) = self.host.json("status");
        serde_json::from_value(status["host"].clone()).unwrap()
    }

    pub fn status(&self) -> Value {
        self.host.json("status").0
    }

    /// Lines of the record about `question` with this event.
    pub fn lines(&self, event: &str, question: QuestionId) -> Vec<Value> {
        let question = json!(question);
        let mut lines = self.host.record();
        lines.retain(|line| line["event"] == event && line["question"] == question);
        lines
    }
}

pub fn hub_config(address: SocketAddr) -> String {
    format!("name = \"hub\"\nlisten = \"{address}\"\n")
}

pub fn satellite_config(name: &str, way: SocketAddr) -> String {
    format!(
        "role = \"satellite\"\nname = \"{name}\"\n[trial]\napns_endpoint = \
         \"http://127.0.0.1:9\"\ndial = \"{way}\"\n"
    )
}

/// `yebisu-bell link new` on `hub`, up to the code.
pub fn link_new(hub: &Site) -> (Running, String) {
    let command = hub.host.command(["link", "new", "--json"]).spawn();
    let mut linking = Running::of(command.unwrap());
    let shown = linking.next();
    assert_eq!(shown["is"], "join_code", "{shown}");
    (linking, shown["code"].as_str().unwrap().to_owned())
}

/// Lets `site` join, with both commands as a person uses them.
pub fn join(hub: &Site, site: &Site) -> Value {
    let (mut linking, code) = link_new(hub);
    let (joined, well) = site.host.json(&format!("join {code}"));
    assert!(well && joined["is"] == "joined", "{joined}");
    assert_eq!(linking.next()["is"], "linked");
    assert!(linking.ended().1);
    joined
}

/// A hub, `names.len()` satellites that have joined it, and a paired phone.
pub struct Fleet {
    pub hub: Site,
    pub address: SocketAddr,
    pub satellites: Vec<Site>,
    pub ways: Vec<Way>,
    pub phone: Phone,
}

impl Fleet {
    pub async fn new(names: &[&str]) -> Self {
        let address = free_port();
        let hub = Site::started(&hub_config(address));
        let phone = paired(&hub, 1).await;
        let mut fleet = Self {
            hub,
            address,
            satellites: Vec::new(),
            ways: Vec::new(),
            phone,
        };
        for name in names {
            let way = Way::to(address).await;
            let mut site = Site::new(&satellite_config(name, way.address));
            join(&fleet.hub, &site);
            site.start();
            fleet.satellites.push(site);
            fleet.ways.push(way);
        }
        fleet.connected().await;
        fleet
    }

    /// Waits until every satellite is linked.
    pub async fn connected(&self) {
        let count = self.satellites.len();
        self.until("every host to be reachable", |state| {
            let hosts = state["hosts"].as_array().unwrap();
            let up = hosts.iter().filter(|host| host["reachable"] == true);
            up.count() == count + 1
        })
        .await;
    }

    /// Waits for a state of the hub as the phone sees it.
    pub async fn until(&self, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let began = Instant::now();
        loop {
            let state = self.phone.state().await;
            if wanted(&state) {
                return state;
            }
            if began.elapsed() > LIMIT {
                let links = self.satellites.iter().zip(&self.ways);
                let links = links.map(|(site, way)| (site.status()["hub"].clone(), way.is_cut()));
                panic!("waited for {what}: {:?} {state}", links.collect::<Vec<_>>());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    pub async fn reachable(&self, site: usize, reachable: bool) -> Duration {
        let began = Instant::now();
        let host = json!(self.satellites[site].id());
        self.until("a host to change", |state| {
            let hosts = state["hosts"].as_array().unwrap();
            hosts
                .iter()
                .any(|known| known["host"] == host && known["reachable"] == reachable)
        })
        .await;
        began.elapsed()
    }

    /// The open card with this command in it.
    pub async fn card(&self, command: &str) -> Card {
        let has = |card: &Value| card["body"].as_str().unwrap().contains(command);
        let state = self
            .until(command, |state| {
                state["cards"].as_array().unwrap().iter().any(has)
            })
            .await;
        let cards = state["cards"].as_array().unwrap();
        let card = cards.iter().find(|card| has(card)).unwrap();
        serde_json::from_value(card.clone()).unwrap()
    }

    pub async fn gone(&self, question: QuestionId) {
        let question = json!(question);
        self.until("a question to end", |state| {
            let cards = state["cards"].as_array().unwrap();
            cards.iter().all(|card| card["question"] != question)
        })
        .await;
    }
}

/// A press on the first choice with this effect.
pub fn press(phone: &Phone, card: &Card, effect: &str, number: u8) -> Answer {
    let effect = json!(effect);
    let mut choices = card.parts[0].choices.iter();
    let choice = choices
        .find(|choice| json!(choice.effect) == effect)
        .unwrap();
    phone.press(card, &choice.id, choice.need, number)
}

/// What the device was told, also when the hub could not say it yet.
pub async fn told(fleet: &Fleet, answer: &Answer) -> String {
    let body = serde_json::to_value(answer).unwrap();
    let reply = fleet.phone.client.post("/v1/answer", &body).await;
    if reply.status != 200 {
        return reply.error();
    }
    let reply = reply.json();
    let word = if reply["result"] == "closed" {
        "detail"
    } else {
        "result"
    };
    reply[word].as_str().unwrap().to_owned()
}

/// `yebisu-bell pair` on `hub`, and a phone that does its part.
pub async fn paired(hub: &Site, seed: u8) -> Phone {
    let mut command = hub.host.command(["pair", "--json"]);
    let mut pair = Running::of(command.stdin(Stdio::piped()).spawn().unwrap());
    let code = pair.next();
    let (token, fingerprint) = link(code["link"].as_str().unwrap());
    let address = code["address"].as_str().unwrap();
    let address = address.strip_prefix("https://").unwrap();
    let client = Client::new(address.parse().unwrap(), bytes(&fingerprint));
    let mut phone = Phone::new(seed, client);
    phone.hub = hub.id();
    let claimed = phone
        .client
        .post("/v1/pair/claim", &phone.claim_body(&token))
        .await
        .ok();
    assert_eq!(pair.next()["is"], "claimed");
    pair.type_in(&format!("{}\n", claimed["code"].as_str().unwrap()));
    let done = pair.next();
    phone.device = serde_json::from_value(done["device"].clone()).unwrap();
    assert!(pair.ended().1);
    phone.sign_in().await;
    phone
}

pub fn bytes(hex: &str) -> [u8; 32] {
    let byte = |at: usize| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).unwrap();
    std::array::from_fn(byte)
}

/// An agent that waits for permission to run one command.
pub struct Asking {
    pub agent: Agent,
    pub hook: Hook,
    pub id: String,
    command: String,
}

impl Asking {
    pub fn new(state: &Path, command: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut agent = Agent::new();
        agent.session = format!("11111111-2222-3333-4444-{number:012}");
        let id = format!("toolu_{number}");
        agent.calls(&id, command);
        let input = agent.event("PermissionRequest", command);
        let hook = agent.command_of(Path::new(PROGRAM), state);
        let hook = Hook::start_with(hook, input.to_string().as_bytes());
        Self {
            agent,
            hook,
            id,
            command: command.to_owned(),
        }
    }

    /// Plays the agent to the end: it takes what its hook decides, and says so
    /// in its transcript, as the real one does.
    pub fn finish(self) -> Taken {
        let left: Left = self.hook.finish_within(PATIENT);
        assert_eq!((left.code, left.stderr.len()), (Some(0), 0), "{left:?}");
        let mut decision = None;
        if !left.stdout.is_empty() {
            let output: Value = serde_json::from_slice(&left.stdout).unwrap();
            let behavior = &output["hookSpecificOutput"]["decision"]["behavior"];
            let taken = behavior.as_str().unwrap().to_owned();
            self.agent.takes(&self.id, &taken);
            decision = Some(taken);
        }
        Taken {
            decision,
            agent: self.agent,
            command: self.command,
            id: self.id,
        }
    }

    pub fn waits(&mut self) -> bool {
        self.hook.is_running()
    }
}

/// What a hook decided for its agent.
pub struct Taken {
    decision: Option<String>,
    /// Its transcript has to stay until the program has read it.
    agent: Agent,
    command: String,
    id: String,
}

/// Stops a hook as Claude Code does when the person answers at the terminal.
pub fn answer_at_terminal(hook: i32) {
    let kill = std::process::Command::new("kill")
        .args(["-s", "TERM", &hook.to_string()])
        .status();
    assert!(kill.unwrap().success());
}

impl Taken {
    /// The call ran, and the agent tells its hooks.
    pub fn goes_on(&self, state: &Path) {
        let mut input = self.agent.event("PostToolUse", &self.command);
        input["tool_use_id"] = json!(self.id);
        input["tool_response"] = json!({ "stdout": "" });
        let hook = self.agent.command_of(Path::new(PROGRAM), state);
        Hook::start_with(hook, input.to_string().as_bytes()).finish();
    }

    pub fn is(&self) -> Option<&str> {
        self.decision.as_deref()
    }
}

/// [`Asking::finish`] beside whatever else a test does.
pub async fn finishing(asking: Asking) -> Taken {
    let finish = tokio::task::spawn_blocking(move || asking.finish());
    finish.await.unwrap()
}
