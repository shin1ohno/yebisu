//! The same against the real programs, in a directory of their own:
//!
//! ```sh
//! YEBISU_BELL_HERDR=/path/to/herdr YEBISU_BELL_HERDR_CORE=/path/to/herdr-core \
//!   cargo test -p yebisu-bell --test herdr_live -- --nocapture
//! ```
//!
//! Without the variables these tests do nothing. The agent is a script that
//! draws what Claude Code draws; no agent and no network is involved.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use std::{
    io::{BufRead as _, BufReader, Write as _},
    os::unix::{fs::PermissionsExt as _, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use support::{Events, Folder, start};
use yebisu_bell::{
    Error,
    herdr::discover::Places,
    origin::Input,
    source::{
        AgentKey, Episode, Observed, SourceEvent,
        herdr::{HerdrSource, Settings},
    },
};
use yebisu_bell_core::{ask::Ask, desk::Closed, fleet::AgentState};

/// An isolated installation: every path below one directory.
struct Host {
    folder: Folder,
    program: PathBuf,
    server: Option<Child>,
}

impl Host {
    fn new(variable: &str) -> Option<Self> {
        let Some(program) = std::env::var_os(variable) else {
            eprintln!("skipped: {variable} is not set");
            return None;
        };
        let folder = Folder::new();
        for name in ["config/herdr", "state", "run", "work", "agent"] {
            std::fs::create_dir_all(folder.join(name)).unwrap();
        }
        let private = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(folder.join("run"), private.clone()).unwrap();
        std::fs::write(
            folder.join("config/herdr/config.toml"),
            "onboarding = false\n[update]\nversion_check = false\nmanifest_check = false\n",
        )
        .unwrap();
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/claude.sh"),
            folder.join("agent/claude"),
        )
        .unwrap();
        std::fs::set_permissions(folder.join("agent/claude"), private).unwrap();
        let made = Command::new("mkfifo")
            .arg(folder.join("agent/control"))
            .status();
        assert!(made.unwrap().success());
        Some(Self {
            folder,
            program: program.into(),
            server: None,
        })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.folder.0)
            .env("SHELL", "/bin/sh")
            .env("LANG", "C.UTF-8")
            .env("XDG_CONFIG_HOME", self.folder.join("config"))
            .env("XDG_STATE_HOME", self.folder.join("state"))
            .env("XDG_DATA_HOME", self.folder.join("state"))
            .env("XDG_CACHE_HOME", self.folder.join("state"))
            .env("XDG_RUNTIME_DIR", self.folder.join("run"))
            .current_dir(self.folder.join("work"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn settings(&self) -> Settings {
        let folder = self.folder.0.clone();
        Settings {
            places: Places::from_env(move |name| {
                let below = |path: &str| Some(folder.join(path).into_os_string());
                match name {
                    "HOME" => below("."),
                    "XDG_CONFIG_HOME" => below("config"),
                    "XDG_STATE_HOME" => below("state"),
                    "XDG_RUNTIME_DIR" => below("run"),
                    _ => None,
                }
            }),
            ..Settings::default()
        }
    }

    /// Tells the agent what to draw.
    fn agent(&self, command: &str) {
        let mut control = std::fs::OpenOptions::new()
            .write(true)
            .open(self.folder.join("agent/control"))
            .unwrap();
        writeln!(control, "{command}").unwrap();
    }

    /// What the agent read from its terminal so far.
    async fn keys(&self, wanted: &str) -> String {
        let file = self.folder.join("agent/keys");
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            let keys = std::fs::read_to_string(&file).unwrap_or_default();
            if keys.contains(wanted) || Instant::now() > end {
                return keys;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        for stop in [["server", "stop"], ["server", "stop"]] {
            let _ = self.command().args(stop).status();
        }
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
    }
}

/// One JSON line to a socket and back.
fn call(socket: &Path, request: &Value) -> Value {
    let mut stream = UnixStream::connect(socket).unwrap();
    writeln!(stream, "{request}").unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

fn herdr(socket: &Path, method: &str, params: Value) -> Value {
    call(
        socket,
        &json!({"id": "test", "method": method, "params": params}),
    )["result"]
        .clone()
}

async fn answers(socket: &Path) {
    let end = Instant::now() + Duration::from_secs(20);
    while UnixStream::connect(socket).is_err() {
        assert!(Instant::now() < end, "the server did not start");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn state(event: &SourceEvent, wanted: AgentState) -> Option<Observed> {
    match event {
        SourceEvent::Agents { agents, .. } => {
            agents.iter().find(|agent| agent.state == wanted).cloned()
        }
        _ => None,
    }
}

fn asked(event: &SourceEvent) -> Option<(Episode, Ask)> {
    match event {
        SourceEvent::Asked { episode, ask, .. } => Some((*episode, (**ask).clone())),
        _ => None,
    }
}

fn ended(event: &SourceEvent) -> Option<(Episode, Closed)> {
    match event {
        SourceEvent::Ended { episode, how, .. } => Some((*episode, *how)),
        _ => None,
    }
}

/// From the agent's drawing to the event, `count` times, in milliseconds.
async fn measure(host: &Host, events: &mut Events, count: usize) -> Vec<u128> {
    let mut times = Vec::new();
    for round in 0..count {
        for (command, wanted) in [
            (format!("ask round-{round}"), AgentState::Waiting),
            ("work".to_owned(), AgentState::Working),
        ] {
            let drawn = Instant::now();
            host.agent(&command);
            events.find(|event| state(event, wanted)).await;
            times.push(drawn.elapsed().as_millis());
            // Not in step with anybody's timer.
            let pause = 400 + u64::try_from(round).unwrap() * 37 % 300;
            tokio::time::sleep(Duration::from_millis(pause)).await;
        }
    }
    times.sort_unstable();
    times
}

/// What must hold for a waiting agent, whichever server it runs in.
async fn answer_in_the_app(host: &Host, source: &HerdrSource, events: &mut Events) -> AgentKey {
    let started = Instant::now();
    host.agent("ask git push origin main");
    let (waiting, _) = events.find(|event| state(event, AgentState::Waiting)).await;
    assert_eq!(waiting.name, "claude");
    let ((episode, ask), _) = events.find(asked).await;
    println!(
        "asked {} ms after the agent drew it",
        started.elapsed().as_millis()
    );
    assert_eq!(ask.title, "claude が許可を待っています");
    assert!(ask.body.contains("git push origin main"), "{}", ask.body);
    assert!(ask.body.ends_with("2. No"), "{}", ask.body);

    let terminals = source.terminals();
    let screen = terminals
        .screen(&waiting.key, None, Duration::ZERO)
        .await
        .unwrap();
    let bold = screen.rows.iter().flatten().find(|run| run.bold);
    assert_eq!(bold.unwrap().text, "Bash");

    let typed = Input::Text("日本語 と\nABC".to_owned());
    terminals.input(&waiting.key, &typed).await.unwrap();
    assert!(host.keys("ABC").await.contains("日本語 と\nABC"));
    let keys = ["1", "enter"].map(str::to_owned);
    terminals
        .input(&waiting.key, &Input::Keys(keys.to_vec()))
        .await
        .unwrap();
    assert!(host.keys("ABC1\r").await.ends_with("ABC1\r"));

    host.agent("work");
    let (end, _) = events.find(ended).await;
    assert_eq!(end, (episode, Closed::AnsweredAtTerminal));
    assert!(matches!(events.next().await, SourceEvent::Resumed { .. }));
    waiting.key
}

#[tokio::test]
async fn herdr_1() {
    let Some(mut host) = Host::new("YEBISU_BELL_HERDR") else {
        return;
    };
    let socket = host.folder.join("config/herdr/herdr.sock");
    let (source, mut events) = start(host.settings());
    host.server = Some(host.command().arg("server").spawn().unwrap());
    answers(&socket).await;
    let made = herdr(
        &socket,
        "workspace.create",
        json!({"cwd": host.folder.join("work"), "label": "作業"}),
    );
    let pane = made["root_pane"]["pane_id"].as_str().unwrap().to_owned();
    let line = format!("{}\n", host.folder.join("agent/claude").display());
    herdr(
        &socket,
        "pane.send_text",
        json!({"pane_id": pane, "text": line}),
    );
    let (idle, _) = events.find(|event| state(event, AgentState::Idle)).await;
    assert_eq!(idle.place, "作業");
    let layouts = || herdr(&socket, "session.snapshot", json!({}))["snapshot"]["layouts"].clone();
    let before = layouts();

    let key = answer_in_the_app(&host, &source, &mut events).await;
    assert_eq!(before, layouts(), "a read or a key changed the layout");
    assert_eq!(
        source.terminals().folder(&key).unwrap(),
        host.folder.join("work")
    );
    let times = measure(&host, &mut events, 12).await;
    println!("herdr 1, drawn to event, ms: {times:?}");
    assert!(*times.last().unwrap() < 1_500, "{times:?}");

    // Another run of the server has a pane of the same name.
    host.agent("ask late");
    let ((episode, _), _) = events.find(asked).await;
    let _ = host.command().args(["server", "stop"]).status();
    let _ = host.server.take().unwrap().wait();
    let (end, _) = events.find(ended).await;
    assert_eq!(end, (episode, Closed::Withdrawn));
    host.server = Some(host.command().arg("server").spawn().unwrap());
    answers(&socket).await;
    herdr(
        &socket,
        "pane.send_text",
        json!({"pane_id": pane, "text": line}),
    );
    let (again, _) = events.find(|event| state(event, AgentState::Idle)).await;
    let name = |key: &AgentKey| match key {
        AgentKey::Herdr { pane, .. } => pane.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        name(&again.key),
        name(&key),
        "Herdr gave the pane another name"
    );
    assert_ne!(again.key, key);
    let stale = Input::Keys(vec!["1".to_owned()]);
    let refused = source.terminals().input(&key, &stale).await;
    assert!(
        matches!(refused, Err(Error::NotFound("terminal"))),
        "{refused:?}"
    );
    assert_eq!(host.keys("1").await, "");

    // The agent ends. For a moment the server still lists it, but nothing that
    // was meant for it may reach the shell.
    host.agent("exit");
    tokio::time::sleep(Duration::from_millis(60)).await;
    let trace = host.folder.join("work/trace");
    let text = Input::Text(format!("touch {}\n", trace.display()));
    let refused = source.terminals().input(&again.key, &text).await;
    assert!(
        matches!(refused, Err(Error::NotFound("terminal"))),
        "{refused:?}"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!trace.exists());
}

#[tokio::test]
async fn herdr_core() {
    let Some(host) = Host::new("YEBISU_BELL_HERDR_CORE") else {
        return;
    };
    let socket = host.folder.join("run/herdr-core/default.sock");
    let (source, mut events) = start(host.settings());
    assert!(
        host.command()
            .args(["server", "start"])
            .status()
            .unwrap()
            .success()
    );
    answers(&socket).await;
    let agent = host.folder.join("agent/claude");
    let run = call(
        &socket,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "terminal.run",
            "params": {"argv": [agent], "cwd": host.folder.join("work")}}),
    );
    let size = |answer: &Value| (answer["cols"].clone(), answer["rows"].clone());
    let address = run["result"]["address"].clone();
    events.find(|event| state(event, AgentState::Idle)).await;
    let key = answer_in_the_app(&host, &source, &mut events).await;
    assert!(matches!(&key, AgentKey::Core { address: found, .. } if *found == address));
    let after = call(
        &socket,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "terminal.get",
            "params": {"terminal": address}}),
    );
    assert_eq!(
        size(&run["result"]),
        size(&after["result"]),
        "the terminal was resized"
    );
    let times = measure(&host, &mut events, 12).await;
    println!("herdr-core, drawn to event, ms: {times:?}");
    assert!(*times.last().unwrap() < 1_000, "{times:?}");
}
