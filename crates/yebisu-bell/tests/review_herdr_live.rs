//! Findings of the review that need a real herdr-core, in a directory of its
//! own. Without YEBISU_BELL_HERDR_CORE these tests do nothing.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use serde_json::{Value, json};
use std::{
    io::{BufRead as _, BufReader, Write as _},
    os::unix::{fs::PermissionsExt as _, net::UnixStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use support::{Folder, start};
use yebisu_bell::{
    herdr::discover::Places,
    origin::Input,
    source::{SourceEvent, herdr::Settings},
};
use yebisu_bell_core::fleet::AgentState;

/// herdr-core with a shell in it; stopped at the end.
struct Core {
    folder: Folder,
    program: PathBuf,
}

impl Core {
    fn new() -> Option<Self> {
        let program = std::env::var_os("YEBISU_BELL_HERDR_CORE")?;
        let folder = Folder::new();
        for name in ["config", "state", "run", "work", "agent"] {
            std::fs::create_dir_all(folder.join(name)).unwrap();
        }
        let private = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(folder.join("run"), private.clone()).unwrap();
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/claude.sh");
        std::fs::copy(script, folder.join("agent/claude")).unwrap();
        std::fs::set_permissions(folder.join("agent/claude"), private).unwrap();
        let made = Command::new("mkfifo")
            .arg(folder.join("agent/control"))
            .status();
        assert!(made.unwrap().success());
        let core = Self {
            folder,
            program: program.into(),
        };
        assert!(core.server("start").unwrap().success());
        Some(core)
    }

    fn server(&self, what: &str) -> std::io::Result<std::process::ExitStatus> {
        Command::new(&self.program)
            .args(["server", what])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.folder.0)
            .env("SHELL", "/bin/sh")
            .env("LANG", "C.UTF-8")
            .env("XDG_CONFIG_HOME", self.folder.join("config"))
            .env("XDG_STATE_HOME", self.folder.join("state"))
            .env("XDG_RUNTIME_DIR", self.folder.join("run"))
            .current_dir(self.folder.join("work"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
    }

    fn socket(&self) -> PathBuf {
        self.folder.join("run/herdr-core/default.sock")
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.server("stop");
    }
}

fn call(socket: &Path, method: &str, params: &Value) -> Value {
    let mut stream = UnixStream::connect(socket).unwrap();
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    writeln!(stream, "{request}").unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str::<Value>(&line).unwrap()["result"].take()
}

/// herdr-core looks at the foreground program twice a second. Until then
/// `terminal.get` still names the agent that has ended, and `core_input`
/// believes it: what a person typed for the agent runs in the shell.
#[tokio::test]
#[ignore = "finding: text for an agent that ended in herdr-core runs in its shell"]
async fn text_for_an_agent_that_ended_in_herdr_core_does_not_reach_the_shell() {
    let Some(core) = Core::new() else { return };
    let socket = core.socket();
    let end = Instant::now() + Duration::from_secs(20);
    while UnixStream::connect(&socket).is_err() {
        assert!(Instant::now() < end, "the server did not start");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let work = core.folder.join("work");
    let made = call(
        &socket,
        "terminal.run",
        &json!({"argv": ["/bin/sh", "-i"], "cwd": work}),
    );
    let (sender, settings) = (made["address"].clone(), {
        let run = core.folder.join("run");
        Settings {
            places: Places {
                core: vec![run.join("herdr-core")],
                ..Places::default()
            },
            ..Settings::default()
        }
    });
    let (source, mut events) = start(settings);
    let program = core.folder.join("agent/claude");
    call(
        &socket,
        "terminal.send",
        &json!({"terminal": sender, "text": program, "force": true}),
    );
    let idle = |event: &SourceEvent| match event {
        SourceEvent::Agents { agents, .. } => agents
            .iter()
            .find(|agent| agent.name == "claude" && agent.state == AgentState::Idle)
            .map(|agent| agent.key.clone()),
        _ => None,
    };
    let (key, _) = events.find(idle).await;
    // So that the end comes just after a look of herdr-core.
    tokio::time::sleep(Duration::from_secs(1)).await;

    let mut ran = Vec::new();
    let mut control = std::fs::OpenOptions::new()
        .write(true)
        .open(core.folder.join("agent/control"))
        .unwrap();
    writeln!(control, "exit").unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    let ended = Instant::now();
    for number in 0..10 {
        let trace = work.join(format!("trace{number}"));
        let text = Input::Text(format!("touch {}\n", trace.display()));
        let typed = source.terminals().input(&key, &text).await;
        ran.push((ended.elapsed().as_millis(), typed.is_ok(), trace));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let ran: Vec<_> = ran
        .into_iter()
        .map(|(at, accepted, trace)| (at, accepted, trace.exists()))
        .collect();
    assert!(
        ran.iter().all(|(_, _, executed)| !executed),
        "(ms after the end, accepted, executed by the shell): {ran:?}"
    );
}
