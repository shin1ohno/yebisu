//! `serve`: opens the sockets and runs until SIGTERM.

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::Arc;

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::{mpsc, oneshot};
use tokio_rustls::TlsAcceptor;
use yebisu_bell_trial::evidence::Line;
use yebisu_bell_trial::wire::frame::{hex, sha256};
use yebisu_bell_trial::wire::keys::random;
use yebisu_bell_trial::{Error, Result};

use crate::config::{Config, key_file};
use crate::devices::Devices;
use crate::http::{self, Hub};
use crate::mutant::Mutant;
use crate::origin::{Link, Message, Origin, Presses, Settings};
use crate::push::{Access, Pusher};
use crate::record::Record;
use crate::{control, der};

const WAITING: usize = 256;

fn io(source: std::io::Error) -> Error {
    Error::Io {
        action: "open a socket",
        source,
    }
}

pub async fn run() -> Result<()> {
    let mutant = Mutant::from_environment()?;
    let config = Config::load()?;
    let state = config.state.clone();
    let identity = key_file(&state.join("identity.key"))?;
    let host = sha256(&identity.public());
    let epoch = hex(&random::<16>()?);
    let (lines, _) = yebisu_bell_trial::record::read(&state)?;
    let receipts = if mutant.is("forgets-old-receipts") {
        BTreeSet::new()
    } else {
        known_receipts(&lines)
    };
    let presses = if mutant.is("forgets-old-presses") {
        Presses::default()
    } else {
        // Those the last start had only committed are decided now.
        let mut decided = lines.clone();
        decided.extend(half_done(&lines).into_iter().map(|line| Line {
            fields: undecided(&lines, line),
            ..line.clone()
        }));
        Presses::read(&decided)
    };
    let last = lines.iter().filter_map(|line| line.number("seq")).max();
    let last = last.filter(|_| !mutant.is("counts-anew")).unwrap_or(0);
    let record = Arc::new(Record::open(&state, epoch.clone(), last, mutant)?);
    let start = json!({ "host": hex(&host), "version": "0.0.0-reference+trial" });
    record.write("start", start)?;
    if !mutant.is("forgets-the-half-done") {
        for line in half_done(&lines) {
            let mut fields = json!({});
            for name in ["question", "request"] {
                fields[name] = json!(line.text(name));
            }
            if !has(&lines, "handed_over", line) {
                fields["result"] = json!("unknown");
                record.write("handed_over", fields)?;
            }
            record.write("answer_decided", undecided(&lines, line))?;
        }
    }
    if !mutant.is("forgets-the-old-epoch") {
        // Before the first new question, every old one is over.
        for question in unresolved(&lines) {
            let line = json!({
                "question": question, "by": "agent_gone", "reason": "withdrawn",
            });
            record.write("resolved", line)?;
        }
    }
    let devices = Arc::new(Devices::load(state.join("devices.json"), mutant));
    let access = Access {
        address: config.apns,
        key: config.push_key.clone(),
        key_id: config.key_id.clone(),
        team_id: config.team_id.clone(),
        topic: config.topic.clone(),
    };
    let pusher = Arc::new(Pusher::new(access, devices.clone(), record.clone(), mutant));
    let settings = Settings {
        host,
        name: config.name.clone(),
        lifetime: config.lifetime,
        handover: config.handover,
        high_risk: config.high_risk.clone(),
        mutant,
    };
    let origin = Origin::new(settings, presses, record.clone(), devices.clone(), pusher);
    let (sender, inbox) = mpsc::channel(WAITING);
    let mut owner = tokio::spawn(origin.run(inbox));
    let hub = Arc::new(Hub {
        host,
        name: config.name.clone(),
        epoch,
        devices,
        record,
        origin: sender.clone(),
        receipts: std::sync::Mutex::new(receipts),
        mutant,
    });

    let authority = key_file(&state.join("tls/authority.key"))?;
    let leaf = key_file(&state.join("tls/server.key"))?;
    let chain = der::chain(&authority, &leaf, config.listen.ip())?;
    let url = format!(
        "https://{}/pair#t=TOKEN&fp={}",
        config.listen,
        hex(&sha256(&chain.authority))
    );
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(vec![chain.leaf, chain.authority], chain.key)?;
    let hooks = socket(&state.join("bell.sock"))?;
    tokio::spawn(serve_hooks(hooks, sender.clone()));
    let controls = socket(&state.join("control.sock"))?;
    tokio::spawn(serve_controls(controls, hub.clone(), url.into()));
    let listener = TcpListener::bind(config.listen).await.map_err(io)?;
    tokio::spawn(serve_phones(
        listener,
        TlsAcceptor::from(Arc::new(tls)),
        hub,
    ));

    let mut end = signal(SignalKind::terminate()).map_err(io)?;
    tokio::select! {
        _ = end.recv() => {
            let (done, finished) = oneshot::channel();
            sender.send(Message::Stop(done)).await.map_err(|_| Error::Task)?;
            finished.await.map_err(|_| Error::Task)
        }
        ended = &mut owner => ended.map_err(|_| Error::Task)?,
    }
}

fn has(lines: &[Line], event: &str, of: &Line) -> bool {
    lines
        .iter()
        .any(|line| line.event() == event && line.text("request") == of.text("request"))
}

/// Answers that were committed when the last start ended, without a result.
fn half_done(lines: &[Line]) -> Vec<&Line> {
    let committed = lines.iter().filter(|line| line.event() == "committed");
    committed
        .filter(|line| !has(lines, "answer_decided", line))
        .collect()
}

/// `answer_decided` for one of them. Unless the last start had already written
/// down how the hand-over ended, nobody knows what became of it.
fn undecided(lines: &[Line], committed: &Line) -> Value {
    let text = |name: &str| committed.text(name);
    let handed = lines.iter().find(|line| {
        line.event() == "handed_over" && line.text("request") == committed.text("request")
    });
    json!({
        "event": "answer_decided", "question": text("question"), "device": text("device"),
        "request": text("request"), "content": text("content"),
        "outcome": { "result": handed.map_or("unknown", |line| line.text("result")) },
    })
}

/// Questions that an earlier start of the program never resolved.
fn unresolved(lines: &[Line]) -> BTreeSet<String> {
    let mut open = BTreeSet::new();
    for line in lines {
        match line.event() {
            "wait" => {
                open.insert(line.text("question").to_owned());
            }
            "resolved" => {
                open.remove(line.text("question"));
            }
            _ => {}
        }
    }
    open
}

/// Receipts stay known across restarts, else a repeated batch would count
/// twice.
fn known_receipts(lines: &[Line]) -> BTreeSet<(String, String, String)> {
    let of = |line: &Line, name| line.text(name).to_owned();
    lines
        .iter()
        .filter(|line| line.event() == "receipt")
        .map(|line| (of(line, "device"), of(line, "push"), of(line, "seen")))
        .collect()
}

fn socket(path: &Path) -> Result<UnixListener> {
    // Left over from a killed program.
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).map_err(io)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(io)?;
    Ok(listener)
}

async fn serve_phones(listener: TcpListener, tls: TlsAcceptor, hub: Arc<Hub>) {
    while let Ok((stream, _)) = listener.accept().await {
        let (tls, hub) = (tls.clone(), hub.clone());
        tokio::spawn(async move {
            let Ok(stream) = tls.accept(stream).await else {
                return;
            };
            let service = service_fn(move |request| http::serve(hub.clone(), request));
            let _ = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

async fn serve_controls(listener: UnixListener, hub: Arc<Hub>, url: Arc<str>) {
    while let Ok((stream, _)) = listener.accept().await {
        let (hub, url) = (hub.clone(), url.clone());
        tokio::spawn(async move {
            if let Err(error) = control::serve(stream, hub, url).await {
                eprintln!("control: {error}");
            }
        });
    }
}

async fn serve_hooks(listener: UnixListener, origin: mpsc::Sender<Message>) {
    while let Ok((stream, _)) = listener.accept().await {
        let origin = origin.clone();
        tokio::spawn(async move {
            // A hook that goes away is an event of its own, not an error.
            let _ = serve_hook(stream, origin).await;
        });
    }
}

async fn serve_hook(stream: UnixStream, origin: mpsc::Sender<Message>) -> Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let mut line = String::new();
    reader.read_line(&mut line).await.map_err(io)?;
    let event: Value = serde_json::from_str(&line)?;
    let tell = |message| async { origin.send(message).await.map_err(|_| Error::Task) };
    if event["hook_event_name"] != "PermissionRequest" {
        tell(Message::Event(event)).await?;
        return writer.write_all(b"\n").await.map_err(io);
    }
    let (decision, decided) = oneshot::channel();
    let (printed, print) = oneshot::channel();
    let (id, named) = oneshot::channel();
    let link = Link {
        decision,
        printed: print,
    };
    tell(Message::Ask { event, link, id }).await?;
    let question = named.await.map_err(|_| Error::Task)?;
    let mut word = String::new();
    tokio::select! {
        _ = reader.read_line(&mut word) => tell(Message::Gone(question)).await,
        decision = decided => {
            // Without a decision the empty line releases the hook.
            let text = decision.unwrap_or_default();
            writer.write_all(format!("{text}\n").as_bytes()).await.map_err(io)?;
            if !text.is_empty() {
                let _ = reader.read_line(&mut word).await;
                let _ = printed.send(word == "printed\n");
            }
            Ok(())
        }
    }
}
