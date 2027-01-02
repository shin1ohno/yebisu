use super::recorded;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
    net::{UnixListener, UnixStream},
    sync::broadcast,
    task::JoinHandle,
};

/// The recorded pane.
pub const PANE: &str = "w2:p1";

/// What the fake says now; every answer has the recorded shape.
pub struct State {
    pub snapshot: Value,
    pub read: Value,
    pub ansi: Value,
    pub explain: Value,
    pub pane: Value,
    /// The first process of the pane.
    pub shell: u32,
    /// The agent and its folder, where they are not the recorded ones.
    pub other: Option<(&'static str, PathBuf)>,
    /// Requests in order: method and parameters.
    pub asked: Vec<(String, Value)>,
    /// Sent instead of the next answers.
    pub garbage: Option<Vec<u8>>,
    /// How long it takes for the methods whose names begin so.
    pub slow: (&'static str, Duration),
    /// What reached the terminal, and when.
    pub typed: Vec<(Instant, Value)>,
}

pub struct Herdr1 {
    pub socket: PathBuf,
    state: Arc<Mutex<State>>,
    events: broadcast::Sender<String>,
    task: JoinHandle<()>,
}

impl Herdr1 {
    /// Listens at `folder/herdr.sock` with one idle agent.
    pub fn start(folder: &Path) -> Self {
        std::fs::create_dir_all(folder).unwrap();
        let socket = folder.join("herdr.sock");
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let state = Arc::new(Mutex::new(State {
            snapshot: recorded("herdr1", "snapshot_idle"),
            read: recorded("herdr1", "read_blocked"),
            ansi: recorded("herdr1", "read_visible_ansi"),
            explain: recorded("herdr1", "explain_blocked"),
            pane: recorded("herdr1", "pane_blocked"),
            shell: 1,
            other: None,
            asked: Vec::new(),
            garbage: None,
            slow: ("pane.", Duration::ZERO),
            typed: Vec::new(),
        }));
        let (events, _) = broadcast::channel(64);
        let task = tokio::spawn(serve(listener, Arc::clone(&state), events.clone()));
        Self {
            socket,
            state,
            events,
            task,
        }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Goes to a recorded state, such as `blocked`, and sends the event that
    /// Herdr sent for it.
    pub fn go(&self, name: &str) {
        {
            let mut state = self.state();
            let seq = state.snapshot["result"]["snapshot"]["agents"][0]["state_change_seq"]
                .as_u64()
                .unwrap_or(1);
            state.snapshot = recorded("herdr1", &format!("snapshot_{name}"));
            let agents = &mut state.snapshot["result"]["snapshot"]["agents"];
            if let Some(agent) = agents.get_mut(0) {
                agent["state_change_seq"] = json!(seq + 1);
            }
            let screen = if name == "blocked" { name } else { "working" };
            state.read = recorded("herdr1", &format!("read_{screen}"));
            state.explain = recorded("herdr1", &format!("explain_{screen}"));
        }
        let events = recorded("herdr1", "events");
        let event = events.as_array().unwrap().iter().find(|event| {
            event["data"]["agent_status"] == name
                || (name == "exited" && !event["data"]["released"].is_null())
        });
        self.send(&event.unwrap().to_string());
    }

    /// Shows other text in the terminal, which no event tells.
    pub fn show(&self, from: &str, to: &str) {
        let mut state = self.state();
        for answer in ["read", "ansi"] {
            let answer = if answer == "read" {
                &mut state.read
            } else {
                &mut state.ansi
            };
            let text = &mut answer["result"]["read"]["text"];
            let changed = text.as_str().unwrap().replace(from, to);
            assert_ne!(text.as_str().unwrap(), changed, "{from} is not shown");
            *text = json!(changed);
        }
    }

    pub fn send(&self, line: &str) {
        let _ = self.events.send(format!("{line}\n"));
    }

    /// The parameters of every request of `method` so far.
    pub fn asked(&self, method: &str) -> Vec<Value> {
        self.state()
            .asked
            .iter()
            .filter(|(name, _)| name == method)
            .map(|(_, params)| params.clone())
            .collect()
    }

    /// Ends the server as a stop does: the socket file stays.
    pub fn stop(self) {
        self.task.abort();
        self.send("");
    }
}

async fn serve(
    listener: UnixListener,
    state: Arc<Mutex<State>>,
    events: broadcast::Sender<String>,
) {
    // Aborting this task drops the connections with it.
    let mut connections = tokio::task::JoinSet::new();
    while let Ok((stream, _)) = listener.accept().await {
        connections.spawn(connection(stream, Arc::clone(&state), events.subscribe()));
    }
}

async fn connection(
    stream: UnixStream,
    state: Arc<Mutex<State>>,
    mut events: broadcast::Receiver<String>,
) {
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    if BufReader::new(read).read_line(&mut line).await.unwrap_or(0) == 0 {
        return;
    }
    let request: Value = serde_json::from_str(&line).unwrap();
    let method = request["method"].as_str().unwrap().to_owned();
    let params = request["params"].clone();
    let (garbage, slow) = {
        let mut state = state.lock().unwrap();
        state.asked.push((method.clone(), params.clone()));
        (state.garbage.clone(), state.slow)
    };
    if method.starts_with(slow.0) {
        // It goes on with what it has begun, whoever still waits for that.
        tokio::time::sleep(slow.1).await;
    }
    for typed in [&params["text"], &params["keys"]] {
        if typed.as_str().is_some() || typed.get(0).is_some() {
            let now = Instant::now();
            state.lock().unwrap().typed.push((now, typed.clone()));
        }
    }
    if let Some(garbage) = garbage {
        let _ = write.write_all(&garbage).await;
        return;
    }
    let mut answer = {
        let state = state.lock().unwrap();
        answer(&state, &method, &params)
    };
    answer["id"] = request["id"].clone();
    let _ = write.write_all(format!("{answer}\n").as_bytes()).await;
    if method != "events.subscribe" || !answer["error"].is_null() {
        return;
    }
    while let Ok(event) = events.recv().await {
        if write.write_all(event.as_bytes()).await.is_err() {
            return;
        }
    }
}

fn snapshot(state: &State) -> Value {
    let mut snapshot = state.snapshot.clone();
    let agent = snapshot["result"]["snapshot"]["agents"].get_mut(0);
    if let (Some((name, folder)), Some(agent)) = (&state.other, agent) {
        agent["agent"] = json!(name);
        agent["cwd"] = json!(folder);
        agent["foreground_cwd"] = json!(folder);
        agent["agent_session"] = Value::Null;
    }
    snapshot
}

fn answer(state: &State, method: &str, params: &Value) -> Value {
    let target = [&params["pane_id"], &params["target"]]
        .into_iter()
        .find_map(Value::as_str);
    let agents = &state.snapshot["result"]["snapshot"]["agents"];
    if target.is_some_and(|target| target != PANE) {
        return recorded("herdr1", "pane_not_found");
    }
    match method {
        "session.snapshot" => snapshot(state),
        "events.subscribe" => {
            let unknown = params["subscriptions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|one| {
                    let pane = &one["pane_id"];
                    !pane.is_null()
                        && !agents
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|a| a["pane_id"] == *pane)
                });
            if unknown {
                recorded("herdr1", "subscribe_unknown_pane")
            } else {
                recorded("herdr1", "events")[0].clone()
            }
        }
        "pane.read" if params["format"] == "ansi" => state.ansi.clone(),
        "pane.read" => state.read.clone(),
        "pane.get" if agents[0].is_null() => recorded("herdr1", "pane_shell"),
        "pane.get" => state.pane.clone(),
        "pane.process_info" => json!({"result": {"type": "pane_process_info",
            "process_info": {"pane_id": PANE, "shell_pid": state.shell}}}),
        "agent.explain" => state.explain.clone(),
        "agent.send_keys" if agents[0].is_null() => recorded("herdr1", "send_keys_no_agent"),
        "agent.send_keys" | "pane.send_input" => recorded("herdr1", "send_keys"),
        _ => recorded("herdr1", "invalid_request"),
    }
}
