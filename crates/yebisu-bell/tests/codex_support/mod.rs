//! A stand-in for the Codex app server: it says only what a test tells it to,
//! in the messages of Codex 0.180.0, and shows what this program sent.

#![allow(dead_code, clippy::unwrap_used, clippy::panic)]

use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{
        UnixListener, UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{mpsc, oneshot},
    task::JoinHandle,
    time::timeout,
};
use yebisu_bell::{
    clock::SystemClock,
    herdr::directory::Directory,
    paths::StateDir,
    source::{
        Channel, Episode, HandOff, Right, SourceEvent,
        codex::{self, Seat},
        herdr::Claims,
    },
};
use yebisu_bell_core::{
    answer::PartAnswer,
    ask::Ask,
    desk::{Closed, Commit, HandOver},
    id::{QuestionId, RequestId},
    policy::Policy,
    trust::Level,
};

#[path = "../support/rights.rs"]
pub mod rights;

pub const THREAD: &str = "00000000-0000-4000-8000-000000000001";
const PATIENCE: Duration = Duration::from_secs(12);

pub async fn soon<T>(what: &str, work: impl Future<Output = T>) -> T {
    match timeout(PATIENCE, work).await {
        Ok(done) => done,
        Err(_) => panic!("nothing within {PATIENCE:?}: {what}"),
    }
}

/// The program under test in front of a server that has not started yet.
pub struct Host {
    pub folder: TempDir,
    pub events: mpsc::Receiver<SourceEvent>,
    /// The terminals that show Codex; `None` when the system does not tell.
    pub seats: Seats,
    pub directory: Directory,
    pub source: JoinHandle<()>,
}

pub fn seat(pid: u32, folder: &Path) -> Seat {
    Seat {
        pid,
        started: "then".to_owned(),
        folder: Some(folder.to_owned()),
        ..Seat::default()
    }
}

/// Starts a server for this `CODEX_HOME`.
pub fn listen_now(home: &Path) -> UnixListener {
    let socket = home.join("app-server-control/app-server-control.sock");
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&socket);
    UnixListener::bind(&socket).unwrap()
}

/// The same, with a socket that looks old enough to be connected to.
pub fn listen(home: &Path) -> UnixListener {
    let listener = listen_now(home);
    let socket = home.join("app-server-control/app-server-control.sock");
    let old = rustix::fs::Timespec {
        tv_sec: 1_000_000_000,
        tv_nsec: 0,
    };
    let times = rustix::fs::Timestamps {
        last_access: old,
        last_modification: old,
    };
    let (here, plain) = (rustix::fs::CWD, rustix::fs::AtFlags::empty());
    rustix::fs::utimensat(here, &socket, &times, plain).unwrap();
    listener
}

/// Accepts this program and lets it say hello.
pub async fn meet(listener: &UnixListener) -> Server {
    let mut server = Server::accept(listener).await;
    let hello = server.call("initialize").await;
    assert_eq!(hello["params"]["clientInfo"]["name"], "yebisu-bell");
    // It would promise that a person sees the whole of what they allow.
    let capabilities = &hello["params"]["capabilities"];
    assert!(capabilities.get("requiredHumanApproval").is_none());
    server.reply(&hello, json!({ "userAgent": "x" })).await;
    assert_eq!(server.next().await, json!({ "method": "initialized" }));
    server
}

type Seats = Arc<Mutex<Option<Vec<Seat>>>>;

fn start(
    home: &Path,
    seats: &Seats,
    directory: &Directory,
    state: Option<StateDir>,
) -> (JoinHandle<()>, mpsc::Receiver<SourceEvent>) {
    let (sender, events) = mpsc::channel(64);
    let parts = codex::Parts {
        events: sender,
        clock: SystemClock::shared(),
        policy: Policy::default(),
        directory: directory.clone(),
        claims: Claims::default(),
        state,
        lifetime_ms: 60_000,
    };
    let seen = Arc::clone(seats);
    let look: codex::Look = Arc::new(move || {
        let now = seen.lock().unwrap().clone();
        Box::pin(async move { now })
    });
    let context = codex::Context::new(home.to_owned(), look, parts);
    (tokio::spawn(codex::run(context)), events)
}

impl Host {
    pub fn new() -> Self {
        // The system's own folder is too long for a socket's address on macOS.
        let folder = tempfile::tempdir_in("/tmp").unwrap();
        // As the system names it, also where temporary folders are links.
        let work = folder.path().canonicalize().unwrap();
        let seats = Arc::new(Mutex::new(Some(vec![seat(u32::MAX, &work)])));
        let directory = Directory::default();
        let (source, events) = start(folder.path(), &seats, &directory, None);
        Self {
            source,
            folder,
            events,
            seats,
            directory,
        }
    }

    /// The program ends without a word and starts again, with what it keeps in
    /// a file. Before the first restart it keeps nothing.
    pub fn restart(&mut self) {
        self.source.abort();
        let state = StateDir::open(self.folder.path().join("state")).unwrap();
        let folder = self.folder.path();
        (self.source, self.events) = start(folder, &self.seats, &self.directory, Some(state));
    }

    /// What Codex programs have a terminal from now on.
    pub fn sit(&self, seats: &[Seat]) {
        self.seats.lock().unwrap().replace(seats.to_vec());
    }

    pub fn work(&self) -> PathBuf {
        self.folder.path().canonicalize().unwrap()
    }

    pub fn file(&self) -> PathBuf {
        self.work().join("thread.jsonl")
    }

    pub fn listen(&self) -> UnixListener {
        listen(self.folder.path())
    }

    /// Meets it at a new server, with no thread loaded.
    pub async fn server(&self) -> Server {
        let mut server = meet(&self.listen()).await;
        let list = server.call("thread/loaded/list").await;
        server
            .reply(&list, json!({ "data": [], "nextCursor": null }))
            .await;
        // A terminal that is there begins the thread.
        server.started(None).await;
        server
    }

    /// Lets `THREAD` wait and this program join it.
    pub async fn joined(&self, server: &mut Server) {
        server.waits(true).await;
        let resume = server.call("thread/resume").await;
        let params = json!({ "threadId": THREAD, "excludeTurns": true });
        assert_eq!(resume["params"], params);
        server.reply(&resume, self.thread()).await;
    }

    pub fn thread(&self) -> Value {
        json!({ "cwd": self.work(), "thread": { "id": THREAD, "path": self.file() } })
    }

    pub async fn event(&mut self) -> SourceEvent {
        soon("an event", self.events.recv()).await.unwrap()
    }

    pub async fn asked(&mut self) -> Asked {
        let SourceEvent::Asked {
            episode,
            ask,
            channel,
            repeats,
            ..
        } = self.event().await
        else {
            panic!("no question");
        };
        assert!(matches!(self.event().await, SourceEvent::Folder { .. }));
        let answer = match channel {
            Channel::Once(answer) => Some(answer),
            Channel::TerminalOnly => None,
        };
        Asked {
            episode,
            ask: *ask,
            answer,
            repeats,
        }
    }

    pub async fn ended(&mut self) -> (Episode, Closed) {
        match self.event().await {
            SourceEvent::Ended { episode, how, .. } => (episode, how),
            other => panic!("{other:?}"),
        }
    }

    /// Nothing is told for a moment.
    pub async fn quiet(&mut self) {
        let next = timeout(Duration::from_millis(300), self.events.recv()).await;
        assert!(next.is_err(), "{next:?}");
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.source.abort();
    }
}

pub struct Asked {
    pub episode: Episode,
    pub ask: Ask,
    pub answer: Option<oneshot::Sender<HandOff>>,
    pub repeats: Option<Episode>,
}

pub fn picks(choice: &str) -> Vec<PartAnswer> {
    vec![PartAnswer {
        choices: vec![choice.to_owned()],
        text: None,
    }]
}

impl Asked {
    /// Hands an accepted answer over, as the origin does. `None` when the
    /// question takes none any more.
    pub fn answer(&mut self, answers: Vec<PartAnswer>) -> Option<oneshot::Receiver<HandOver>> {
        self.answer_with(answers, rights::lasting())
    }

    /// The same from a device whose `right` a test can end.
    pub fn answer_with(
        &mut self,
        answers: Vec<PartAnswer>,
        right: Right,
    ) -> Option<oneshot::Receiver<HandOver>> {
        let commit = Commit {
            question: QuestionId::from_bytes([1; 16]),
            device: rights::DEVICE,
            request: RequestId::from_bytes([3; 16]),
            level: Level::Presence,
            answers,
            reply: None,
        };
        let (done, result) = oneshot::channel();
        let hand_off = HandOff {
            commit,
            right,
            done,
        };
        self.answer.take()?.send(hand_off).ok()?;
        Some(result)
    }
}

pub async fn result(handed: oneshot::Receiver<HandOver>) -> HandOver {
    soon("a result", handed).await.unwrap()
}

/// One connection of this program.
pub struct Server {
    read: OwnedReadHalf,
    write: OwnedWriteHalf,
}

impl Server {
    pub async fn accept(listener: &UnixListener) -> Self {
        let (mut stream, _) = soon("a connection", listener.accept()).await.unwrap();
        Self::shake_hands(&mut stream).await;
        let (read, write) = stream.into_split();
        Self { read, write }
    }

    async fn shake_hands(stream: &mut UnixStream) {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        let reply = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n";
        stream.write_all(reply.as_bytes()).await.unwrap();
    }

    /// The next message of this program.
    pub async fn next(&mut self) -> Value {
        soon("a message", self.read()).await
    }

    async fn read(&mut self) -> Value {
        assert_eq!(self.read.read_u8().await.unwrap(), 0x81);
        let length = match self.read.read_u8().await.unwrap() & 0x7F {
            126 => usize::from(self.read.read_u16().await.unwrap()),
            127 => usize::try_from(self.read.read_u64().await.unwrap()).unwrap(),
            length => usize::from(length),
        };
        let mask = self.read.read_u32().await.unwrap().to_be_bytes();
        let mut bytes = vec![0; length];
        self.read.read_exact(&mut bytes).await.unwrap();
        for (byte, mask) in bytes.iter_mut().zip(mask.iter().cycle()) {
            *byte ^= mask;
        }
        serde_json::from_slice(&bytes).unwrap()
    }

    /// The next message, which must be this call.
    pub async fn call(&mut self, method: &str) -> Value {
        let call = self.next().await;
        assert_eq!(call["method"], method, "{call}");
        call
    }

    /// This program says nothing for a moment. A message that has begun would
    /// be lost, so this is for the end of a test, or for true silence.
    pub async fn silent(&mut self) {
        let next = timeout(Duration::from_millis(400), self.read()).await;
        assert!(next.is_err(), "{next:?}");
    }

    pub async fn send(&mut self, message: Value) {
        let text = message.to_string();
        let mut frame = vec![0x81, 127];
        frame.extend((text.len() as u64).to_be_bytes());
        frame.extend(text.as_bytes());
        self.write.write_all(&frame).await.unwrap();
    }

    pub async fn reply(&mut self, call: &Value, result: Value) {
        self.send(json!({ "id": call["id"], "result": result }))
            .await;
    }

    pub async fn notice(&mut self, method: &str, params: Value) {
        self.send(json!({ "method": method, "params": params }))
            .await;
    }

    pub async fn waits(&mut self, waits: bool) {
        let flags = if waits {
            json!(["waitingOnApproval"])
        } else {
            json!([])
        };
        let status = json!({ "type": "active", "activeFlags": flags });
        let params = json!({ "threadId": THREAD, "status": status });
        self.notice("thread/status/changed", params).await;
    }

    /// A turn begins.
    pub async fn works(&mut self) {
        self.waits(false).await;
    }

    /// The turn is over.
    pub async fn idle(&mut self) {
        let params = json!({ "threadId": THREAD, "status": { "type": "idle" } });
        self.notice("thread/status/changed", params).await;
    }

    /// A new thread, which may be that of a subagent.
    pub async fn started(&mut self, parent: Option<&str>) {
        let thread = json!({ "id": THREAD, "parentThreadId": parent });
        self.notice("thread/started", json!({ "thread": thread }))
            .await;
    }

    /// What every client of a thread hears when one of them opens it.
    pub async fn goal(&mut self) {
        let params = json!({ "threadId": THREAD });
        self.notice("thread/goal/cleared", params).await;
    }

    pub async fn command(&mut self, id: Value, item: &str) {
        self.send(command(id, item)).await;
    }

    pub async fn resolved(&mut self, id: Value) {
        let params = json!({ "threadId": THREAD, "requestId": id });
        self.notice("serverRequest/resolved", params).await;
    }

    pub async fn item(&mut self, item: &str, status: &str) {
        let item = json!({ "type": "commandExecution", "id": item, "status": status });
        let params = json!({ "item": item, "threadId": THREAD, "turnId": "turn" });
        self.notice("item/completed", params).await;
    }
}

/// As recorded from 0.180.0.
pub fn command(id: Value, item: &str) -> Value {
    json!({
        "method": "item/commandExecution/requestApproval", "id": id,
        "params": {
            "kind": "command", "threadId": THREAD, "turnId": "turn", "itemId": item,
            "startedAtMs": 1_798_106_346_977_u64, "environmentId": "local", "reason": "Create a file?",
            "command": "/bin/bash -lc 'touch same.txt && echo base'", "cwd": "/home/user/project",
            "availableDecisions": ["accept", "cancel"],
        },
    })
}

/// A question with the options A and B.
pub fn question(id: Value, item: &str, secret: bool) -> Value {
    let options =
        json!([{ "label": "A", "description": "a" }, { "label": "B", "description": "b" }]);
    let asked = json!({
        "id": "db", "header": "DB", "question": "どれにしますか?", "isOther": true,
        "isSecret": secret, "options": options,
    });
    json!({
        "method": "item/tool/requestUserInput", "id": id,
        "params": {
            "threadId": THREAD, "turnId": "turn", "itemId": item, "questions": [asked],
            "isBlocking": false, "autoResolutionMs": null,
        },
    })
}
