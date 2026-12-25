//! A real Herdr 1 server of the test's own, in a directory of its own, and the
//! questions a person's client would ask it. The recorder's own client is
//! never used here.

use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub fn sleep(ms: u64) {
    thread::sleep(Duration::from_millis(ms));
}

pub struct Server {
    binary: PathBuf,
    child: Option<Child>,
    pub dir: tempfile::TempDir,
}

impl Server {
    /// `None`, with a message, when no binary was given to test with.
    pub fn start() -> Option<Self> {
        let Some(binary) = std::env::var_os("YEBISU_HERDR1_TEST_BINARY") else {
            eprintln!("skipped: YEBISU_HERDR1_TEST_BINARY names no Herdr 1 binary");
            return None;
        };
        // A socket's path has to stay below 104 bytes.
        let dir = tempfile::Builder::new()
            .prefix("yh1-")
            .tempdir()
            .unwrap_or_else(|e| panic!("{e}"));
        let config = dir.path().join("herdr");
        fs::create_dir_all(&config).unwrap_or_else(|e| panic!("{e}"));
        let settings =
            "onboarding = false\n[update]\nversion_check = false\nmanifest_check = false\n";
        fs::write(config.join("config.toml"), settings).unwrap_or_else(|e| panic!("{e}"));
        fs::write(dir.path().join("program.py"), include_str!("program.py"))
            .unwrap_or_else(|e| panic!("{e}"));
        let mut server = Self {
            binary: binary.into(),
            child: None,
            dir,
        };
        server.boot();
        Some(server)
    }

    pub fn socket(&self) -> PathBuf {
        self.dir.path().join("herdr/herdr.sock")
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// The program itself, pointed at this server and no other.
    pub fn herdr(&self) -> Command {
        let mut command = Command::new(&self.binary);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("HERDR") {
                command.env_remove(name);
            }
        }
        let home = self.dir.path();
        command
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home)
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("XDG_RUNTIME_DIR", home)
            .env("SHELL", "/bin/bash")
            .env("PS1", "$ ")
            // Shells that end late would write into the removed directory.
            .env("HISTFILE", "/dev/null")
            .current_dir(home);
        command
    }

    pub fn boot(&mut self) {
        let log = fs::File::create(self.path("server.out")).unwrap_or_else(|e| panic!("{e}"));
        let child = self
            .herdr()
            .arg("server")
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap_or_else(|e| panic!("{e}")))
            .stderr(log)
            .spawn()
            .unwrap_or_else(|e| panic!("{e}"));
        self.child = Some(child);
        self.wait_for("the server", |server| {
            server.try_call("ping", &json!({})).is_some()
        });
    }

    pub fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    /// Asks the server to end, which saves its layout.
    pub fn end(&mut self) {
        let _ = self.try_call("server.stop", &json!({}));
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
    }

    /// Ends the server as a crash would.
    pub fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn wait_for(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done(self) {
            assert!(Instant::now() < end, "{what} did not happen");
            sleep(50);
        }
    }

    pub fn try_call(&self, method: &str, params: &Value) -> Option<Value> {
        let mut stream = UnixStream::connect(self.socket()).ok()?;
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .ok()?;
        let line = format!(
            "{}\n",
            json!({"id": "t", "method": method, "params": params})
        );
        stream.write_all(line.as_bytes()).ok()?;
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).ok()?;
        serde_json::from_slice(&answer).ok()
    }

    pub fn call(&self, method: &str, params: Value) -> Value {
        let answer = self
            .try_call(method, &params)
            .unwrap_or_else(|| panic!("{method}: no answer"));
        answer
            .get("result")
            .cloned()
            .unwrap_or_else(|| panic!("{method}: {answer}"))
    }

    /// A pane in a workspace of its own, with a shell that is ready.
    pub fn pane(&self, name: &str) -> String {
        let made = self.call(
            "workspace.create",
            json!({"cwd": self.dir.path(), "label": name, "focus": false}),
        );
        let pane = text(&made["root_pane"]["pane_id"]);
        self.wait_for("a prompt", |server| !server.screen(&pane).trim().is_empty());
        pane
    }

    pub fn screen(&self, pane: &str) -> String {
        let read = self.call(
            "pane.read",
            json!({"pane_id": pane, "source": "visible", "format": "ansi", "lines": 1000}),
        );
        text(&read["read"]["text"])
    }

    pub fn type_line(&self, pane: &str, line: &str) {
        self.call(
            "pane.send_input",
            json!({"pane_id": pane, "text": line, "keys": ["enter"]}),
        );
    }

    /// Runs `program.py` in a pane.
    pub fn run(&self, pane: &str, arguments: &str) {
        let program = self.path("program.py");
        self.type_line(pane, &format!("python3 {} {arguments}", program.display()));
    }

    /// Somebody else's client that holds a pane at another size.
    pub fn control(&self, pane: &str, cols: u16, rows: u16) -> Child {
        self.herdr()
            .args(["terminal", "session", "control", pane])
            .args(["--cols", &cols.to_string(), "--rows", &rows.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// CPU seconds the server has used.
    pub fn cpu(&self) -> f64 {
        cpu(Path::new(&format!("/proc/{}/stat", self.pid())))
    }
}

/// User and system time in a `/proc/<pid>/stat`, in seconds.
pub fn cpu(stat: &Path) -> f64 {
    let stat = fs::read_to_string(stat).unwrap_or_default();
    let fields: Vec<&str> = stat
        .rsplit(')')
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect();
    let ticks = |at: usize| -> f64 {
        fields
            .get(at)
            .and_then(|field| field.parse().ok())
            .unwrap_or(0.0)
    };
    (ticks(11) + ticks(12)) / 100.0
}

pub fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_else(|| panic!("no text: {value}"))
        .to_owned()
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.try_call("server.stop", &json!({}));
        // After a handoff the server is not our child.
        for _ in 0..40 {
            if self.try_call("ping", &json!({})).is_none() {
                break;
            }
            sleep(50);
        }
        if let Some(child) = &mut self.child {
            for _ in 0..40 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                sleep(50);
            }
        }
        self.kill();
    }
}
