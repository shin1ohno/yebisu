//! The released programs, each in a directory of its own. A test gets one only
//! when the variable that names the program is set.

use super::Folder;
use serde_json::{Value, json};
use std::{
    io::{BufRead as _, BufReader, Write as _},
    os::unix::{fs::PermissionsExt as _, net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use yebisu_bell::{herdr::discover::Places, source::herdr::Settings};

/// An isolated installation: every path below one directory.
pub struct Host {
    pub folder: Folder,
    pub program: PathBuf,
    pub server: Option<Child>,
}

impl Host {
    pub fn new(variable: &str) -> Option<Self> {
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

    pub fn command(&self) -> Command {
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

    pub fn settings(&self) -> Settings {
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
    pub fn agent(&self, command: &str) {
        let mut control = std::fs::OpenOptions::new()
            .write(true)
            .open(self.folder.join("agent/control"))
            .unwrap();
        writeln!(control, "{command}").unwrap();
    }

    /// What the agent read from its terminal so far.
    pub async fn keys(&self, wanted: &str) -> String {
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
pub fn call(socket: &Path, request: &Value) -> Value {
    let mut stream = UnixStream::connect(socket).unwrap();
    writeln!(stream, "{request}").unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

pub fn herdr(socket: &Path, method: &str, params: Value) -> Value {
    let request = json!({"id": "test", "method": method, "params": params});
    let mut reply = call(socket, &request);
    assert!(reply["error"].is_null(), "{method}: {reply}");
    reply["result"].take()
}

pub async fn answers(socket: &Path) {
    let end = Instant::now() + Duration::from_secs(20);
    while UnixStream::connect(socket).is_err() {
        assert!(Instant::now() < end, "the server did not start");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The result of one call to herdr-core.
pub fn core(socket: &Path, method: &str, params: Value) -> Value {
    call(
        socket,
        &json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}),
    )["result"]
        .take()
}
