//! The real program in a private directory, with an empty environment.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::Value;
use std::{
    ffi::OsStr,
    fs::{self, Permissions},
    io::{BufRead as _, BufReader, Read as _, Write as _},
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    process::{Child, ChildStdout, Command, Output, Stdio},
    time::{Duration, Instant},
};

const PROGRAM: &str = env!("CARGO_BIN_EXE_yebisu-bell");
/// Far more than anything takes, also on a busy machine.
const LIMIT: Duration = Duration::from_secs(30);

pub struct Host {
    folder: tempfile::TempDir,
}

impl Host {
    pub fn new(config: &str) -> Self {
        let folder = tempfile::Builder::new()
            .prefix("yb")
            .permissions(Permissions::from_mode(0o700))
            // The system's own folder is too long for a socket's address on macOS.
            .tempdir_in("/tmp")
            .unwrap();
        fs::write(folder.path().join("config.toml"), config).unwrap();
        fs::set_permissions(
            folder.path().join("config.toml"),
            Permissions::from_mode(0o600),
        )
        .unwrap();
        Self { folder }
    }

    pub fn state(&self) -> PathBuf {
        self.folder.path().to_owned()
    }

    pub fn command<S: AsRef<OsStr>>(&self, arguments: impl IntoIterator<Item = S>) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .args(arguments)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.folder.path())
            .env("YEBISU_BELL_STATE", self.folder.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Runs a command with something on its standard input.
    pub fn run_with(&self, line: &str, input: &str) -> Output {
        let mut command = self.command(line.split(' '));
        let mut child = command.stdin(Stdio::piped()).spawn().unwrap();
        // One that does not read has ended by itself.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }

    pub fn run(&self, line: &str) -> Output {
        self.command(line.split(' ')).output().unwrap()
    }

    /// What a command prints with `--json`, and whether it says that all is well.
    pub fn json(&self, line: &str) -> (Value, bool) {
        let output = self.run(&format!("{line} --json"));
        let text = String::from_utf8(output.stdout).unwrap();
        let value = serde_json::from_str(&text)
            .unwrap_or_else(|_| panic!("{line}: {text} {:?}", String::from_utf8(output.stderr)));
        (value, output.status.success())
    }

    /// Starts `serve` and waits until it says that it runs.
    pub fn serve(&self) -> Running {
        let mut running = Running::of(self.command(["serve"]).spawn().unwrap());
        let line = running.line();
        assert!(line.contains("runs as"), "{line} {}", running.complaint());
        running
    }

    /// The lines of the host record.
    pub fn record(&self) -> Vec<Value> {
        let mut files: Vec<_> = fs::read_dir(self.folder.path().join("record"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|kind| kind == "jsonl"))
            .collect();
        files.sort();
        files
            .iter()
            .flat_map(|file| {
                let text = fs::read_to_string(file).unwrap();
                let lines: Vec<Value> = text
                    .lines()
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect();
                lines
            })
            .collect()
    }

    pub fn events(&self) -> Vec<String> {
        let name = |line: &Value| line["event"].as_str().unwrap().to_owned();
        self.record().iter().map(name).collect()
    }
}

pub struct Running {
    child: Child,
    output: BufReader<ChildStdout>,
}

impl Running {
    /// Follows a command that was started elsewhere.
    pub fn of(mut child: Child) -> Self {
        let output = BufReader::new(child.stdout.take().unwrap());
        Self { child, output }
    }

    /// The next line of its output.
    pub fn line(&mut self) -> String {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        line
    }

    pub fn next(&mut self) -> Value {
        let line = self.line();
        serde_json::from_str(&line).unwrap_or_else(|_| panic!("{line}{}", self.complaint()))
    }

    pub fn type_in(&mut self, text: &str) {
        let input = self.child.stdin.as_mut().unwrap();
        input.write_all(text.as_bytes()).unwrap();
        input.flush().unwrap();
    }

    /// What it wrote to stderr; waits for its end.
    pub fn complaint(&mut self) -> String {
        let mut text = String::new();
        if let Some(mut stderr) = self.child.stderr.take() {
            stderr.read_to_string(&mut text).unwrap();
        }
        text
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn signal(&self, name: &str) {
        let id = self.child.id().to_string();
        let sent = Command::new("kill").args(["-s", name, &id]).status();
        assert!(sent.unwrap().success());
    }

    /// Waits for the end: how long it took, and whether it was a good one.
    pub fn ended(mut self) -> (Duration, bool) {
        let began = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return (began.elapsed(), status.success());
            }
            assert!(began.elapsed() < LIMIT, "it does not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
