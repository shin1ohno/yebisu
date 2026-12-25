//! A Herdr 1 server that shows exactly what a test tells it to, and changes
//! between two answers when a test wants that.

use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// One pane: physical rows, the last `rows` of which are its screen.
#[derive(Clone)]
pub struct Pane {
    pub id: String,
    pub terminal: String,
    pub cols: u16,
    pub rows: usize,
    /// Text of each row, and whether it goes on in the next one.
    pub lines: Vec<(String, bool)>,
    pub revision: u64,
    pub shell: u32,
    /// Rows the owner scrolled back.
    pub offset: usize,
    pub label: Option<String>,
    pub title: Option<String>,
    pub cwd: String,
    /// A full-screen program has the screen.
    pub full: bool,
}

impl Pane {
    pub fn new(id: &str, terminal: &str) -> Self {
        Self {
            id: id.to_owned(),
            terminal: terminal.to_owned(),
            cols: 40,
            rows: 6,
            lines: vec![(String::new(), false); 6],
            revision: 2,
            shell: 100,
            offset: 0,
            label: None,
            title: None,
            cwd: "/tmp".to_owned(),
            full: false,
        }
    }

    pub fn above(&self) -> usize {
        self.lines.len() - self.rows
    }

    /// Prints a line below the last one that shows something.
    pub fn print(&mut self, line: &str) {
        let screen = self.above();
        let last = self.lines.iter().rposition(|(row, _)| !row.is_empty());
        let next = last.map_or(screen, |last| last + 1);
        let parts = super::row::fold(line, self.cols);
        let end = next + parts.len();
        self.lines
            .resize(self.lines.len().max(end), (String::new(), false));
        for (at, text) in (next..).zip(parts) {
            self.lines[at] = (text.to_owned(), at + 1 < end);
        }
        self.revision += 2;
    }

    fn text(&self, from: usize, to: usize) -> String {
        let mut text = String::new();
        for (row, wraps) in &self.lines[from..=to] {
            text.push_str(row);
            if !wraps {
                text.push('\n');
            }
        }
        text.trim_end().to_owned()
    }

    /// What the server says when it makes this pane.
    pub fn birth(&self) -> Value {
        json!({"event": "pane_created", "data": {"type": "pane_created", "pane": self.info()}})
    }

    fn info(&self) -> Value {
        json!({
            "pane_id": self.id, "terminal_id": self.terminal, "workspace_id": "w1",
            "tab_id": "w1:t1", "focused": true, "agent_status": "unknown",
            "cwd": self.cwd, "label": self.label, "title": self.title, "revision": 0,
            "scroll": {
                "offset_from_bottom": self.offset,
                "max_offset_from_bottom": self.above(),
                "viewport_rows": self.rows,
            },
        })
    }
}

type Hook = Box<dyn FnMut(&str, &mut World) + Send>;

#[derive(Default)]
pub struct World {
    pub panes: Vec<Pane>,
    pub agents: Vec<Value>,
    /// Every question, as it came.
    pub asked: Vec<Value>,
    /// Runs before each answer with the method's name.
    pub before: Option<Hook>,
    /// Connections on which births are said.
    followers: Vec<UnixStream>,
}

impl World {
    pub fn pane(&mut self) -> &mut Pane {
        &mut self.panes[0]
    }

    fn answer(&mut self, question: &Value) -> Value {
        let method = question["method"].as_str().unwrap_or("").to_owned();
        self.asked.push(question.clone());
        if let Some(mut before) = self.before.take() {
            before(&method, self);
            self.before.get_or_insert(before);
        }
        let params = &question["params"];
        match method.as_str() {
            "events.subscribe" => json!({"result": {"type": "subscription_started"}}),
            "ping" => json!({"result": {"type": "pong", "version": "0.9.5", "protocol": 22}}),
            "pane.list" => {
                let panes: Vec<Value> = self.panes.iter().map(Pane::info).collect();
                json!({"result": {"type": "pane_list", "panes": panes}})
            }
            "agent.list" => json!({"result": {"type": "agent_list", "agents": self.agents}}),
            "workspace.list" => json!({"result": {"workspaces": [
                {"workspace_id": "w1", "label": "work", "number": 1}
            ]}}),
            _ => self
                .panes
                .iter()
                .find(|pane| params["pane_id"] == pane.id)
                .map_or_else(
                    || json!({"error": {"code": "pane_not_found", "message": "no"}}),
                    |pane| about(pane, &method, params),
                ),
        }
    }
}

fn about(pane: &Pane, method: &str, params: &Value) -> Value {
    let number = |value: &Value| value.as_u64().unwrap_or(0) as usize;
    match method {
        "pane.get" => json!({"result": {"type": "pane_info", "pane": pane.info()}}),
        "pane.process_info" => json!({"result": {"process_info": {
            "pane_id": pane.id, "shell_pid": pane.shell,
            "foreground_process_group_id": 7,
            "foreground_processes": [{"pid": 7, "name": "bash", "argv": ["bash"], "cwd": "/tmp"}],
        }}}),
        "pane.copy_motion" if number(&params["cursor"]["row"]) < pane.lines.len() => {
            json!({"result": {"content_revision": pane.revision}})
        }
        "pane.selection.read" => {
            let (anchor, cursor) = (&params["anchor"], &params["cursor"]);
            let (from, to) = (number(&anchor["row"]), number(&cursor["row"]));
            let col = number(&cursor["col"]).max(number(&anchor["col"]));
            if to >= pane.lines.len() || col >= usize::from(pane.cols) {
                return json!({"error": {"code": "selection_unavailable", "message": "no"}});
            }
            json!({"result": {"type": "pane_selection", "text": pane.text(from, to)}})
        }
        "pane.read" => {
            let last = |rows: &[(String, bool)]| {
                rows.iter()
                    .rposition(|(row, _)| !row.is_empty())
                    .map_or(0, |at| at + 1)
            };
            let end = match params["source"].as_str() {
                Some("visible") => pane.lines.len() - pane.offset,
                _ if pane.full => pane.lines.len(),
                _ => last(&pane.lines),
            };
            let count = number(&params["lines"]).min(pane.rows);
            let rows = &pane.lines[end.saturating_sub(count)..end];
            let rows: Vec<&str> = rows[..last(rows)]
                .iter()
                .map(|(row, _)| row.as_str())
                .collect();
            json!({"result": {"read": {"text": rows.join("\r\n"), "truncated": false}}})
        }
        _ => json!({"error": {"code": "copy_motion_unavailable", "message": "no"}}),
    }
}

/// The server's thread, its directory and its world.
pub struct Fake {
    world: Arc<Mutex<World>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub dir: tempfile::TempDir,
}

impl Fake {
    pub fn new(panes: Vec<Pane>) -> Self {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir(dir.path().join("herdr")).unwrap_or_else(|e| panic!("{e}"));
        let world = Arc::new(Mutex::new(World {
            panes,
            ..World::default()
        }));
        let mut fake = Self {
            world,
            stop: Arc::default(),
            thread: None,
            dir,
        };
        fake.start();
        fake
    }

    pub fn socket(&self) -> PathBuf {
        self.dir.path().join("herdr/herdr.sock")
    }

    pub fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn start(&mut self) {
        let _ = std::fs::remove_file(self.socket());
        let listener = UnixListener::bind(self.socket()).unwrap_or_else(|e| panic!("{e}"));
        listener
            .set_nonblocking(true)
            .unwrap_or_else(|e| panic!("{e}"));
        self.stop = Arc::default();
        let (stop, world) = (Arc::clone(&self.stop), Arc::clone(&self.world));
        self.thread = Some(thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                let Ok((stream, _)) = listener.accept() else {
                    thread::sleep(Duration::from_micros(200));
                    continue;
                };
                let _ = stream.set_nonblocking(false);
                let mut line = String::new();
                let mut reader = BufReader::new(stream);
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                let question = serde_json::from_str(&line).unwrap_or(Value::Null);
                let mut world = world.lock().unwrap_or_else(PoisonError::into_inner);
                let answer = world.answer(&question);
                let _ = reader.get_mut().write_all(format!("{answer}\n").as_bytes());
                if question["method"] == "events.subscribe" {
                    world.followers.push(reader.into_inner());
                }
            }
        }));
    }

    /// Says an event to everybody who follows them.
    pub fn say(&self, event: &Value) {
        let mut followers = Vec::new();
        for _ in 0..400 {
            // The guard goes before the sleep: whoever sleeps with it shuts out
            // the server's thread, which has the follower to add.
            followers = {
                let world = self.world();
                let streams = world.followers.iter();
                streams.filter_map(|one| one.try_clone().ok()).collect()
            };
            if !followers.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        for mut stream in followers {
            let _ = stream.write_all(format!("{event}\n").as_bytes());
        }
    }

    /// The server is gone; its socket refuses connections.
    pub fn end(&mut self) {
        self.world().followers.clear();
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.end();
    }
}
