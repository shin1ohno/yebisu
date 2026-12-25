//! Real processes and a private state directory for tests/hook_*.rs.

#![allow(dead_code)]

pub mod agent;
pub mod fake;

use serde_json::{Value, json};
use std::{
    io::{BufRead as _, BufReader, Read as _, Write as _},
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

/// `cargo test -p yebisu-bell` builds it as an example, next to the tests.
pub fn program() -> PathBuf {
    let test = std::env::current_exe().expect("this test's path");
    let profile = test
        .parent()
        .and_then(Path::parent)
        .expect("target/PROFILE");
    let program = profile.join("examples/hook_program");
    assert!(
        program.exists(),
        "build it with: cargo build -p yebisu-bell --example hook_program"
    );
    program
}

/// A private directory that disappears with the test. Its path is short: a
/// socket's name has little room.
pub struct State(PathBuf);

impl State {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("yb-{}-{number}", std::process::id()));
        std::fs::create_dir(&path).expect("a new directory");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).expect("chmod");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn socket(&self) -> PathBuf {
        self.0.join("bell.sock")
    }
}

impl Drop for State {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub const SESSION: &str = "11111111-2222-3333-4444-555555555555";

/// A hook input of one event, about one command.
pub fn event(name: &str, command: &str) -> Value {
    json!({
        "session_id": SESSION,
        "transcript_path": "/nowhere/x.jsonl",
        "cwd": "/tmp",
        "permission_mode": "default",
        "hook_event_name": name,
        "tool_name": "Bash",
        "tool_input": {"command": command, "description": "質問"},
    })
}

pub fn question(command: &str) -> Value {
    event("PermissionRequest", command)
}

/// The first message of a hook, for tests that play the hook themselves. The
/// number of `agent` is all it knows about its parent, as on macOS.
pub fn hello(input: &Value, env: &Value, agent: u32) -> Value {
    json!({
        "v": 1, "event": "PermissionRequest", "payload": input, "env": env,
        "pid": std::process::id(), "started": null,
        "parents": [{"pid": agent, "started": null, "name": "", "print": null}],
    })
}

/// One message with its length in front.
pub fn framed(message: &Value) -> Vec<u8> {
    let message = message.to_string();
    let length = u32::try_from(message.len()).expect("a length");
    [&length.to_be_bytes()[..], message.as_bytes()].concat()
}

/// What a hook left behind.
#[derive(Debug)]
pub struct Left {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub after: Duration,
}

impl Left {
    /// The rule for everything that is not an answer.
    pub fn assert_silent(&self) {
        assert_eq!(self.code, Some(0), "{self:?}");
        assert!(self.stdout.is_empty(), "{self:?}");
        assert!(self.stderr.is_empty(), "{self:?}");
    }
}

pub struct Hook {
    pub child: Child,
    pub started: Instant,
}

impl Hook {
    pub fn command(state: &Path) -> Command {
        Self::command_of(&program(), state)
    }

    pub fn command_of(program: &Path, state: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .args(["hook", "claude", "--state"])
            .arg(state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    pub fn start(state: &Path, input: &Value) -> Self {
        Self::start_with(Self::command(state), input.to_string().as_bytes())
    }

    pub fn start_with(mut command: Command, input: &[u8]) -> Self {
        let started = Instant::now();
        let mut child = command.spawn().expect("the hook starts");
        let mut stdin = child.stdin.take().expect("a pipe");
        // A hook may give up before it has read everything.
        let _ = stdin.write_all(input);
        drop(stdin);
        Self { child, started }
    }

    pub fn pid(&self) -> i32 {
        i32::try_from(self.child.id()).expect("a pid")
    }

    pub fn signal(&self, name: &str) {
        let sent = Command::new("kill")
            .args([&format!("-{name}"), &self.pid().to_string()])
            .status();
        assert!(sent.expect("kill runs").success());
    }

    pub fn is_running(&mut self) -> bool {
        self.child.try_wait().expect("a child").is_none()
    }

    /// Waits for the end, at most ten seconds.
    pub fn finish(self) -> Left {
        self.finish_within(Duration::from_secs(10))
    }

    pub fn finish_within(mut self, limit: Duration) -> Left {
        let end = Instant::now() + limit;
        let mut stdout = self.child.stdout.take();
        let mut stderr = self.child.stderr.take();
        // Read beside it: a long answer does not fit into the pipe.
        let output = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(pipe) = &mut stdout {
                pipe.read_to_end(&mut bytes).expect("stdout");
            }
            bytes
        });
        let code = loop {
            if let Some(status) = self.child.try_wait().expect("a child") {
                break status.code();
            }
            if Instant::now() > end {
                let _ = self.child.kill();
                panic!("the hook did not end");
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        let after = self.started.elapsed();
        let mut errors = Vec::new();
        if let Some(pipe) = &mut stderr {
            pipe.read_to_end(&mut errors).expect("stderr");
        }
        Left {
            code,
            stdout: output.join().expect("the reader"),
            stderr: errors,
            after,
        }
    }
}

/// The listener as a process of its own.
pub struct Daemon {
    child: Child,
    commands: ChildStdin,
    lines: std::sync::mpsc::Receiver<String>,
}

impl Daemon {
    pub fn start(state: &Path) -> Self {
        Self::start_with(state, "UNSET", "")
    }

    /// With one variable of tests/hook_support/program.rs set.
    pub fn start_with(state: &Path, name: &str, value: &str) -> Self {
        let mut child = Command::new(program())
            .env(name, value)
            .arg("listen")
            .arg(state)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the listener starts");
        let commands = child.stdin.take().expect("a pipe");
        let stdout = child.stdout.take().expect("a pipe");
        let (sender, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let _ = sender.send(line);
            }
        });
        let daemon = Self {
            child,
            commands,
            lines,
        };
        assert_eq!(daemon.line(), "listening");
        daemon
    }

    /// The next event, waited for at most five seconds.
    pub fn line(&self) -> String {
        self.line_within(Duration::from_secs(5))
    }

    pub fn line_within(&self, time: Duration) -> String {
        self.lines
            .recv_timeout(time)
            .expect("an event of the listener")
    }

    pub fn quiet_for(&self, time: Duration) {
        if let Ok(line) = self.lines.recv_timeout(time) {
            panic!("unexpected: {line}");
        }
    }

    pub fn tell(&mut self, command: &str) {
        writeln!(self.commands, "{command}").expect("the listener reads");
    }

    /// `STOP` and `CONT` play a machine that has no time for the listener.
    pub fn signal(&self, name: &str) {
        let sent = Command::new("kill")
            .args([&format!("-{name}"), &self.child.id().to_string()])
            .status();
        assert!(sent.expect("kill runs").success());
    }

    pub fn kill(mut self) {
        self.child.kill().expect("kill");
        self.child.wait().expect("a child");
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
