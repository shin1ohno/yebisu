//! A herdr-core of the test's own, with its own state, and a client that plays
//! the person and the agents.

use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    io::Write,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use yebisu_recorder::core::frame::{self, Splitter};

/// Fails the test with what went wrong.
pub fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|e| panic!("{e}"))
}

pub fn some<T>(value: Option<T>, what: &str) -> T {
    value.unwrap_or_else(|| panic!("no {what}"))
}

/// The real server, or `None` with a word on how to run the test.
pub fn binary() -> Option<PathBuf> {
    let path = env::var_os("YEBISU_HERDR_CORE_TEST_BINARY").map(PathBuf::from);
    let path = path.map(|path| ok(path.canonicalize()));
    if path.is_none() {
        eprintln!("skipped: set YEBISU_HERDR_CORE_TEST_BINARY to a herdr-core binary to run it");
    }
    path
}

pub fn until(what: &str, seconds: u64, mut done: impl FnMut() -> bool) {
    let since = Instant::now();
    while !done() {
        assert!(
            since.elapsed().as_secs() < seconds,
            "waited {seconds} s for {what}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

pub struct Host {
    pub folder: TempDir,
    binary: PathBuf,
    session: String,
    prints: AtomicU32,
}

impl Host {
    pub fn start(binary: PathBuf) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let folder = ok(tempfile::Builder::new().prefix("yr").tempdir());
        for name in [
            "run",
            "state/herdr-core",
            "config/herdr-core",
            "home",
            "out",
        ] {
            ok(fs::create_dir_all(folder.path().join(name)));
        }
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
        ok(fs::set_permissions(folder.path().join("run"), mode));
        for (name, text) in [
            ("printer.py", include_str!("printer.py")),
            ("screenful.py", include_str!("screenful.py")),
            ("inline.py", include_str!("inline.py")),
            ("sized.py", include_str!("sized.py")),
            ("kernel.py", include_str!("kernel.py")),
        ] {
            ok(fs::write(folder.path().join(name), text));
        }
        let session = format!("n{}", COUNT.fetch_add(1, Ordering::Relaxed));
        let host = Self {
            folder,
            binary,
            session,
            prints: AtomicU32::new(0),
        };
        host.hc(&["server", "start"]);
        until("the core", 10, || {
            UnixStream::connect(host.socket()).is_ok()
        });
        host
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn socket(&self) -> PathBuf {
        self.path(&format!("run/herdr-core/{}.sock", self.session))
    }

    pub fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            // Not in this repository: a report counts what is committed there meanwhile.
            .current_dir(self.folder.path())
            .env("XDG_RUNTIME_DIR", self.path("run"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("HOME", self.path("home"))
            .env("HC_SESSION", &self.session)
            .env_remove("HC_SOCKET")
            .env_remove("HC_TERMINAL_ID")
            .env_remove("HC_TERMINAL_SOCKET")
            .stdin(Stdio::null());
        command
    }

    pub fn hc(&self, arguments: &[&str]) -> Output {
        ok(self.command(&self.binary).args(arguments).output())
    }

    /// Asks `kernel.py` what this system does without any core, and says it.
    pub fn ask_kernel(&self, arguments: &[&str]) {
        let mut python = self.command(Path::new("python3"));
        let said = ok(python.arg(self.path("kernel.py")).args(arguments).output());
        println!("{}", String::from_utf8_lossy(&said.stdout).trim_end());
        let error = String::from_utf8_lossy(&said.stderr);
        assert!(said.status.success(), "kernel.py {arguments:?}: {error}");
    }

    /// The line feeds that the core has counted of a terminal, and how it ended.
    pub fn counted(&self, address: &str) -> String {
        let file = format!("state/herdr-core/{}/terminals.json", self.session);
        let text = fs::read(self.path(&file)).unwrap_or_default();
        let registry: Value = serde_json::from_slice(&text).unwrap_or_default();
        let all = registry["terminals"].as_object();
        let one = all.and_then(|all| all.values().find(|one| one["address"] == address));
        one.map_or("unknown to the core".to_owned(), |one| {
            format!("printed {} reason {}", one["printed"], one["reason"])
        })
    }

    /// Starts numbered lines; they are printed once `go` is called.
    pub fn print(&self, client: &mut Client, plan: &Plan) -> Print {
        let name = format!("out/{}", self.prints.fetch_add(1, Ordering::Relaxed));
        let (copy, go) = (self.path(&name), self.path(&format!("{name}.go")));
        let winch = self.path(&format!("{name}.winch"));
        let mut argv = vec![
            "python3".to_owned(),
            self.path("printer.py").display().to_string(),
            copy.display().to_string(),
            plan.count.to_string(),
            plan.width.to_string(),
            plan.lines.to_string(),
            plan.pause.to_string(),
            "--go".to_owned(),
            go.display().to_string(),
            "--linger".to_owned(),
            plan.linger.to_string(),
            "--style".to_owned(),
            plan.style.to_owned(),
        ];
        if plan.winch {
            argv.extend(["--winch".to_owned(), winch.display().to_string()]);
        }
        let address = client.run(&argv, &json!({}));
        Print {
            address,
            copy,
            go,
            winch,
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.hc(&["server", "stop"]);
    }
}

/// What the numbered-line program is to do.
#[derive(Clone, Copy)]
pub struct Plan {
    pub count: u32,
    pub width: u32,
    /// Lines in one write, and the time from one write to the next.
    pub lines: u32,
    pub pause: u32,
    /// Seconds it stays after the last line.
    pub linger: u32,
    pub winch: bool,
    /// How the lines are drawn; see `printer.py`.
    pub style: &'static str,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            count: 1000,
            width: 64,
            lines: 16,
            pause: 16,
            linger: 0,
            winch: false,
            style: "plain",
        }
    }
}

pub struct Print {
    pub address: String,
    pub copy: PathBuf,
    go: PathBuf,
    winch: PathBuf,
}

impl Print {
    pub fn go(&self) {
        ok(fs::write(&self.go, ""));
    }

    /// Every size the program was told about, the first one included.
    pub fn sizes(&self) -> Vec<String> {
        let text = fs::read_to_string(&self.winch).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// Whether the terminal has been given the last line.
    pub fn is_done(&self) -> bool {
        self.copy.with_added_extension("done").exists()
    }

    pub fn printed(&self) -> u64 {
        fs::metadata(&self.copy).map_or(0, |found| found.len())
    }
}

/// A framed connection to the core that is not the recorder's.
pub struct Client {
    stream: UnixStream,
    split: Splitter,
    next: u64,
    replies: HashMap<u64, Value>,
}

impl Client {
    pub fn new(host: &Host) -> Self {
        some(Self::try_new(host), "core")
    }

    /// `None` while there is no core, or one that is about to go.
    pub fn try_new(host: &Host) -> Option<Self> {
        let mut stream = UnixStream::connect(host.socket()).ok()?;
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "hello",
            "params": {"generation": 1, "framed": true}});
        stream.write_all(format!("{hello}\n").as_bytes()).ok()?;
        let mut split = Splitter::default();
        while ok(split.line(1 << 20)).is_none() {
            split.fill(&mut stream).ok().filter(|read| *read > 0)?;
        }
        Some(Self {
            stream,
            split,
            next: 0,
            replies: HashMap::new(),
        })
    }

    pub fn call(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        let call = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let message = ok(frame::encode(0, frame::DATA, call.to_string().as_bytes()));
        ok(self.stream.write_all(&message));
        loop {
            while let Some(frame) = ok(self.split.frame()) {
                if frame.channel == 0 {
                    let reply: Value = ok(serde_json::from_slice(frame.payload));
                    self.replies
                        .insert(reply["id"].as_u64().unwrap_or(0), reply);
                }
            }
            if let Some(mut reply) = self.replies.remove(&id) {
                return match reply["error"]["data"]["kind"].as_str() {
                    Some(kind) => Err(kind.to_owned()),
                    None => Ok(reply["result"].take()),
                };
            }
            assert!(
                ok(self.split.fill(&mut self.stream)) > 0,
                "the core hung up"
            );
        }
    }

    /// Runs a program and returns its terminal's address.
    pub fn run(&mut self, argv: &[String], options: &Value) -> String {
        let mut params = json!({"argv": argv, "env": {}});
        if let (Some(params), Some(options)) = (params.as_object_mut(), options.as_object()) {
            params.extend(options.clone());
        }
        let started = ok(self.call("terminal.run", &params));
        some(started["address"].as_str(), "address").to_owned()
    }

    pub fn terminal(&mut self, address: &str) -> Value {
        ok(self.call("terminal.get", &json!({"terminal": address})))
    }

    pub fn size(&mut self, address: &str) -> (u64, u64) {
        let terminal = self.terminal(address);
        let side = |name: &str| some(terminal[name].as_u64(), name);
        (side("cols"), side("rows"))
    }

    /// Sits down as a person would, with a size of their own.
    pub fn sit(&mut self, address: &str, cols: u16, rows: u16) {
        let params = json!({"terminal": address, "observe": false, "cols": cols, "rows": rows});
        ok(self.call("terminal.attach", &params));
    }

    /// Reads a terminal to its end and keeps nothing: the least any viewer does.
    pub fn watch(mut self, address: &str) {
        let params = json!({"terminal": address, "observe": true, "cols": 0, "rows": 0});
        // It may have ended already.
        if self.call("terminal.attach", &params).is_err() {
            return;
        }
        loop {
            let mut credit = Vec::new();
            while let Some(frame) = ok(self.split.frame()) {
                match frame.kind {
                    frame::CLOSE => return,
                    frame::DATA if frame.channel != 0 => {
                        let read = u32::try_from(frame.payload.len())
                            .unwrap_or(0)
                            .to_le_bytes();
                        credit.extend(ok(frame::encode(frame.channel, frame::CREDIT, &read)));
                    }
                    _ => {}
                }
            }
            ok(self.stream.write_all(&credit));
            if ok(self.split.fill(&mut self.stream)) == 0 {
                return;
            }
        }
    }

    pub fn ended(&mut self, address: &str) -> bool {
        self.terminal(address)["state"] != "live"
    }
}
