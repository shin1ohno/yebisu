use super::{front::Front, recorded};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
    net::{UnixListener, UnixStream},
    sync::broadcast,
    task::JoinHandle,
};

/// The recorded terminal with the agent; `t1` beside it runs a shell script.
pub const TERMINAL: &str = "t3";

pub struct State {
    pub list: Value,
    pub get: Value,
    pub read: Value,
    pub paint: String,
    pub asked: Vec<(String, Value)>,
    /// Bytes typed through an attached stream.
    pub typed: Vec<u8>,
}

pub struct Core {
    pub socket: PathBuf,
    state: Arc<Mutex<State>>,
    events: broadcast::Sender<String>,
    task: JoinHandle<()>,
    /// What really runs where the recording has the agent.
    pub front: Front,
}

impl Core {
    pub fn start(folder: &Path) -> Self {
        std::fs::create_dir_all(folder).unwrap();
        let socket = folder.join("default.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        // Holder sockets lie beside it and must be left alone.
        std::fs::write(folder.join("default.holder.sock"), "").unwrap();
        let front = Front::start();
        let mut get = recorded("core", "get_blocked");
        get["result"]["foreground"]["pid"] = json!(front.pid);
        let state = Arc::new(Mutex::new(State {
            list: recorded("core", "list_idle"),
            get,
            read: recorded("core", "read_blocked"),
            paint: recorded("core", "paint").as_str().unwrap().to_owned(),
            asked: Vec::new(),
            typed: Vec::new(),
        }));
        let (events, _) = broadcast::channel(64);
        let task = tokio::spawn(serve(listener, Arc::clone(&state), events.clone()));
        Self {
            socket,
            state,
            events,
            task,
            front,
        }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Goes to a recorded state and sends its recorded `status` event.
    pub fn go(&self, name: &str) {
        self.state().list = recorded("core", &format!("list_{name}"));
        let events = recorded("core", "events");
        let event = events.as_array().unwrap().iter().find(|event| {
            let params = &event["params"];
            params["data"]["status"]["state"] == name
                || (name == "exited" && params["type"] == "finished")
        });
        self.send(event.unwrap());
    }

    pub fn send(&self, event: &Value) {
        let _ = self.events.send(format!("{event}\n"));
    }

    pub fn stop(self) {
        self.task.abort();
    }
}

async fn serve(
    listener: UnixListener,
    state: Arc<Mutex<State>>,
    events: broadcast::Sender<String>,
) {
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
    let mut read = BufReader::new(read);
    loop {
        let mut line = String::new();
        if read.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        let request: Value = serde_json::from_str(&line).unwrap();
        let mut answer = answer(&state, &request);
        answer["id"] = request["id"].clone();
        let framed = request["params"]["framed"] == true;
        if framed {
            answer["result"]["framed"] = json!(true);
        }
        let _ = write.write_all(format!("{answer}\n").as_bytes()).await;
        if framed {
            return frames(read, write, &state).await;
        }
        if request["method"] == "events.subscribe" {
            while let Ok(event) = events.recv().await {
                if write.write_all(event.as_bytes()).await.is_err() {
                    return;
                }
            }
            return;
        }
    }
}

fn answer(state: &Mutex<State>, request: &Value) -> Value {
    let mut state = state.lock().unwrap();
    let method = request["method"].as_str().unwrap().to_owned();
    let params = request["params"].clone();
    state.asked.push((method.clone(), params.clone()));
    let known = params["terminal"].is_null() || params["terminal"] == TERMINAL;
    match method.as_str() {
        _ if !known => recorded("core", "not_found"),
        "hello" => recorded("core", "hello"),
        "events.subscribe" => recorded("core", "subscribe"),
        "terminal.list" => state.list.clone(),
        "terminal.get" => state.get.clone(),
        "terminal.read" => state.read.clone(),
        "terminal.keys" => recorded("core", "keys"),
        "terminal.attach" => recorded("core", "attach"),
        _ => recorded("core", "not_found"),
    }
}

fn frame(channel: u32, kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = channel.to_le_bytes().to_vec();
    out.push(kind);
    out.extend(u32::try_from(payload.len()).unwrap().to_le_bytes());
    out.extend(payload);
    out
}

/// The framed mode: one attach, its paint in two frames, then typed bytes.
async fn frames(
    mut read: impl tokio::io::AsyncRead + Unpin,
    mut write: impl tokio::io::AsyncWrite + Unpin,
    state: &Mutex<State>,
) {
    loop {
        let mut header = [0; 9];
        if read.read_exact(&mut header).await.is_err() {
            return;
        }
        let channel = u32::from_le_bytes(header[..4].try_into().unwrap());
        let length = u32::from_le_bytes(header[5..].try_into().unwrap());
        let mut payload = vec![0; length as usize];
        read.read_exact(&mut payload).await.unwrap();
        match (channel, header[4]) {
            (0, 0) => {
                let request: Value = serde_json::from_slice(&payload).unwrap();
                let answer = answer(state, &request);
                let paint = state.lock().unwrap().paint.clone();
                let (first, second) = paint.as_bytes().split_at(paint.len() / 2);
                let mut out = frame(0, 0, answer.to_string().as_bytes());
                out.extend(frame(1, 0, first));
                out.extend(frame(1, 0, second));
                let _ = write.write_all(&out).await;
            }
            (1, 0) => state.lock().unwrap().typed.extend(payload),
            (1, 2) => {
                let _ = write.write_all(&frame(1, 2, &[])).await;
            }
            _ => {}
        }
    }
}
