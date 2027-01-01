//! Private socketpair peer speaking the pinned core framing and hello protocol.
pub(crate) mod agent_menu;
pub(crate) mod doc;
#[cfg(test)]
pub(crate) mod faults;
mod glyph_qa;
pub(crate) mod history;
pub(crate) mod paste;
#[cfg(test)]
mod qa_tick_tests;
#[cfg(test)]
mod records;
pub(crate) mod sizes;
#[cfg(test)]
pub(crate) mod transport;
pub(crate) mod viewers;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sheprd_core_client::{
    CoreBackend, Method,
    frame::{Decoder, Frame, Kind, encode},
};
use std::{
    io::{Read, Write},
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

/// The remote terminal namespace and documents outlive any one connection.
#[derive(Clone)]
pub(crate) struct Host {
    terminals: Arc<Mutex<Vec<String>>>,
    doc: doc::Store,
    history: history::Store,
    viewers: viewers::Viewers,
    sizes: sizes::Store,
    /// The id its hello gives.
    core_id: String,
    #[cfg(test)]
    faults: faults::Faults,
}
pub(crate) const CORE_ID: &str = "c0ffee";
impl Default for Host {
    fn default() -> Self {
        let doc = doc::Store::qa();
        let mut terminals: Vec<String> = vec!["t1".into(), "t2".into()];
        // A Simulator QA document names live terminals, as the official
        // app's does: one naming ended ones would be taken apart
        // (`core/ended_spaces.rs`) before the checks read it.
        for address in doc.named_terminals() {
            if !terminals.contains(&address) {
                terminals.push(address);
            }
        }
        Self {
            terminals: Arc::new(Mutex::new(terminals)),
            doc,
            history: history::Store::default(),
            viewers: viewers::Viewers::default(),
            sizes: sizes::Store::default(),
            core_id: CORE_ID.into(),
            #[cfg(test)]
            faults: faults::Faults::default(),
        }
    }
}

/// `YEBISU_CORE_QA` (p9, plan v2 7.14): the listed terminals report raw
/// statuses, so AGENTS shows the Error row and leaves the shells out.
fn qa_statuses() -> bool {
    cfg!(target_abi = "sim") && std::env::var_os("YEBISU_CORE_QA").is_some()
}

/// The QA status of a mock terminal: `t2` reports Error; `t1` and every
/// spawned pane report nothing (status-less shells, Q4).
pub(crate) fn qa_status(id: &str) -> Option<Value> {
    (id == "t2").then(|| json!({"app":"qa","state":"error","title":"QA error agent"}))
}

/// T-IM-S4 (#139): the mock has no shell to run a background job, so under
/// `YEBISU_CORE_QA` the typed line `yebisu-139-tick` makes its channel print
/// one `.` per interval for a while. The output moves the cursor while the
/// Simulator check holds a composition open.
struct QaTicks {
    enabled: bool,
    every: Duration,
    typed: Vec<u8>,
    // (channel, next tick, ticks left)
    due: Option<(u32, std::time::Instant, u32)>,
}
impl QaTicks {
    const LINE: &[u8] = b"yebisu-139-tick\r";
    fn new(enabled: bool, every: Duration) -> Self {
        Self {
            enabled,
            every,
            typed: Vec::new(),
            due: None,
        }
    }
    fn typed(&mut self, channel: u32, bytes: &[u8]) {
        if !self.enabled {
            return;
        }
        // Return may arrive as either byte.
        self.typed
            .extend(bytes.iter().map(|&b| if b == b'\n' { b'\r' } else { b }));
        let stale = self.typed.len().saturating_sub(Self::LINE.len());
        self.typed.drain(..stale);
        if self.typed == Self::LINE {
            self.due = Some((channel, std::time::Instant::now() + self.every, 60));
        }
    }
    fn tick(&mut self) -> Option<u32> {
        let (channel, next, left) = self.due.as_mut()?;
        if std::time::Instant::now() < *next {
            return None;
        }
        let channel = *channel;
        *next += self.every;
        *left -= 1;
        if *left == 0 {
            self.due = None;
        }
        Some(channel)
    }
}

type Receipts = mpsc::Receiver<(u32, Vec<u8>)>;
#[cfg(test)]
pub(crate) fn recorded(report_all: bool) -> crate::Result<(CoreBackend, Receipts)> {
    Host::default().recorded(report_all)
}
impl Host {
    /// The parameters of each `method` request any connection sent.
    #[cfg(test)]
    pub(crate) fn asked(&self, method: &str) -> Vec<Value> {
        self.doc
            .requests()
            .iter()
            .filter_map(|body| serde_json::from_str::<Value>(body).ok())
            .filter(|request| request["method"] == method)
            .map(|request| request["params"].clone())
            .collect()
    }
    pub(crate) fn recorded(&self, report_all: bool) -> crate::Result<(CoreBackend, Receipts)> {
        self.with_paste(report_all, paste::Probe::default())
    }
    pub(crate) fn with_paste(
        &self,
        report_all: bool,
        probe: paste::Probe,
    ) -> crate::Result<(CoreBackend, Receipts)> {
        #[cfg(test)]
        {
            self.with_transport(report_all, probe, None)
        }
        #[cfg(not(test))]
        self.with_transport(report_all, probe)
    }
    fn with_transport(
        &self,
        report_all: bool,
        probe: paste::Probe,
        #[cfg(test)] gate: Option<transport::Control>,
    ) -> crate::Result<(CoreBackend, Receipts)> {
        let namespace = self.terminals.clone();
        let doc = self.doc.clone();
        let history = self.history.connect();
        let viewers = self.viewers.clone();
        let connection = viewers.connect();
        let sizes = self.sizes.clone();
        let core_id = self.core_id.clone();
        #[cfg(test)]
        let faults = self.faults.clone();
        let (client, mut server) = UnixStream::pair()?;
        client.set_read_timeout(Some(Duration::from_millis(10)))?;
        client.set_write_timeout(Some(Duration::from_secs(5)))?;
        server.set_read_timeout(Some(Duration::from_millis(10)))?;
        let (send, receive) = mpsc::channel();
        #[cfg(test)]
        let peer = crate::mock_peer::test_end::close_at_test_end(&server);
        std::thread::spawn(move || {
            #[cfg(test)]
            let _peer = peer;
            let _closed = paste::Closed(probe.clone());
            let result = (|| -> Result<(), Box<dyn std::error::Error>> {
                let mut line = Vec::new();
                let mut byte = [0];
                while !line.ends_with(b"\n") {
                    match server.read_exact(&mut byte) {
                        Ok(()) => {}
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) =>
                        {
                            continue;
                        }
                        Err(e) => return Err(e.into()),
                    }
                    line.push(byte[0]);
                }
                let hello: Value = serde_json::from_slice(&line)?;
                let reply = json!({"jsonrpc":"2.0","id":hello["id"],"result":{"generation":1,"version":"0.1.13","framed":true,"features":[],"core":{"id":viewers.core(&core_id),"name":"private-peer"},"methods":Method::ALL.iter().filter(|m| probe.advertise || **m != Method::TerminalPut).map(|m|m.as_str()).collect::<Vec<_>>()}});
                server.write_all(format!("{reply}\n").as_bytes())?;
                let mut decoder = Decoder::default();
                let mut buffer = [0; 8192];
                let mut next_channel = 1;
                let mut channels = std::collections::BTreeMap::<u32, String>::new();
                let mut pending = std::collections::BTreeMap::<usize, Value>::new();
                #[cfg(test)]
                let mut pending_doc: Option<Value> = None;
                let mut ticks = QaTicks::new(qa_statuses(), Duration::from_secs(2));
                // Event subscriptions never echo input; `seen` counts doc events.
                let (mut subscriptions, mut seen) = (std::collections::BTreeSet::new(), 0);
                loop {
                    let frame: Frame = loop {
                        #[cfg(test)]
                        if pending_doc.is_some() && doc.deferred_doc_get_ready() {
                            let request = pending_doc.take().ok_or(crate::Error::CoreState)?;
                            let Some(Ok(result)) = doc.call("doc.get", &request["params"]) else {
                                return Err(crate::Error::CoreState.into());
                            };
                            let reply = json!({"jsonrpc":"2.0","id":request["id"],"result":result});
                            server.write_all(&encode(
                                0,
                                Kind::Data,
                                reply.to_string().as_bytes(),
                            )?)?;
                            doc.finish_deferred_doc_get();
                        }
                        if probe.close.load(std::sync::atomic::Ordering::Acquire) {
                            return Ok(());
                        }
                        if let Some(channel) = ticks.tick()
                            && channels.contains_key(&channel)
                        {
                            server.write_all(&encode(channel, Kind::Data, b".")?)?;
                        }
                        for (terminal, bytes) in history.drain() {
                            for (channel, attached) in &channels {
                                if *attached == terminal {
                                    server.write_all(&encode(*channel, Kind::Data, &bytes)?)?;
                                }
                            }
                        }
                        #[cfg(test)]
                        for (terminal, reason) in faults.take_closing() {
                            let close = json!({"reason": reason}).to_string();
                            for (channel, attached) in &channels {
                                if *attached == terminal {
                                    let end = encode(*channel, Kind::Close, close.as_bytes())?;
                                    server.write_all(&end)?;
                                }
                            }
                            channels.retain(|_, attached| *attached != terminal);
                        }
                        if probe.end.swap(false, std::sync::atomic::Ordering::AcqRel) {
                            for channel in channels.keys() {
                                server.write_all(&encode(
                                    *channel,
                                    Kind::Close,
                                    br#"{"reason":"exited","exit_code":0}"#,
                                )?)?;
                            }
                        }
                        let released = std::mem::take(&mut probe.lock().releases);
                        for (index, receipt) in released {
                            if let Some(request) = pending.remove(&index) {
                                send_put_reply(&mut server, &request, receipt)?;
                                #[cfg(test)]
                                probe
                                    .replies_written
                                    .fetch_add(1, std::sync::atomic::Ordering::Release);
                            }
                        }
                        #[cfg(test)]
                        if !subscriptions.is_empty() && doc.take_end_streams() {
                            for channel in std::mem::take(&mut subscriptions) {
                                server.write_all(&encode(channel, Kind::Close, b"")?)?;
                            }
                        }
                        for line in doc.events_after(&mut seen) {
                            for channel in &subscriptions {
                                server.write_all(&encode(*channel, Kind::Data, &line)?)?;
                            }
                        }
                        #[cfg(test)]
                        probe.before_read.pass();
                        if let Some(frame) = decoder.next_frame()? {
                            break frame;
                        }
                        let count = match server.read(&mut buffer) {
                            Ok(count) => count,
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                ) =>
                            {
                                continue;
                            }
                            Err(e) => return Err(e.into()),
                        };
                        if count == 0 {
                            probe.eof.store(true, std::sync::atomic::Ordering::Release);
                            return Ok(());
                        }
                        decoder.push(&buffer[..count]);
                    };
                    if frame.channel != 0 {
                        if frame.kind == Kind::Close {
                            subscriptions.remove(&frame.channel);
                            // A detached channel gets no more live output.
                            let _detached = channels.remove(&frame.channel);
                            viewers.detach(frame.channel);
                            #[cfg(test)]
                            if _detached.is_some() {
                                probe
                                    .detached
                                    .fetch_add(1, std::sync::atomic::Ordering::Release);
                            }
                        }
                        if frame.kind == Kind::Facts
                            && let Some(terminal) = channels.get(&frame.channel)
                        {
                            viewers.facts(terminal, &frame.payload);
                        }
                        if frame.kind == Kind::Resize {
                            viewers.resize(connection, frame.channel, &frame.payload);
                        }
                        #[cfg(test)]
                        if frame.kind == Kind::Resize
                            && let Some(terminal) = channels.get(&frame.channel)
                        {
                            doc.record_resize(terminal, &frame.payload);
                        }
                        if frame.kind == Kind::Resize
                            && !viewers.observes(connection, frame.channel)
                            && let [a, b, c, d] = frame.payload[..]
                            && let Some(terminal) = channels.get(&frame.channel)
                        {
                            let size = (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
                            sizes.ask(terminal, size, false);
                        }
                        #[cfg(test)]
                        if let (Kind::Resize, Some(terminal), &[a, b, ..]) = (
                            frame.kind,
                            channels.get(&frame.channel),
                            frame.payload.as_slice(),
                        ) {
                            doc.record_columns(terminal, u16::from_le_bytes([a, b]));
                        }
                        if frame.kind == Kind::Data {
                            probe.lock().inputs.push((
                                channels.get(&frame.channel).cloned().unwrap_or_default(),
                                frame.payload.clone(),
                            ));
                            #[cfg(all(target_os = "ios", target_abi = "sim"))]
                            if let Some(home) = std::env::var_os("HOME") {
                                let path = std::path::PathBuf::from(home)
                                    .join("Documents/p9-core-wire.jsonl");
                                if let Ok(mut file) = std::fs::OpenOptions::new()
                                    .create(true)
                                    .append(true)
                                    .open(path)
                                {
                                    let _ = crate::observation::write_jsonl_line(
                                        &mut file,
                                        &json!({"channel":frame.channel,"terminal":channels.get(&frame.channel),"bytes":frame.payload}),
                                    );
                                }
                            }
                            // qa.state's `peer` (S4): bracketed pastes on the wire.
                            #[cfg(all(target_os = "ios", target_abi = "sim"))]
                            crate::qa_ax::peer::wire(&frame.payload);
                            if channels.contains_key(&frame.channel) {
                                if frame.payload == b"exit\r" {
                                    server.write_all(&encode(
                                        frame.channel,
                                        Kind::Data,
                                        b"\r\npane exited",
                                    )?)?;
                                    server.write_all(&encode(
                                        frame.channel,
                                        Kind::Close,
                                        br#"{"reason":"exited","exit_code":0}"#,
                                    )?)?;
                                    channels.remove(&frame.channel);
                                } else {
                                    server.write_all(&encode(
                                        frame.channel,
                                        Kind::Data,
                                        &frame.payload,
                                    )?)?;
                                    ticks.typed(frame.channel, &frame.payload);
                                }
                            }
                            let _ = send.send((frame.channel, frame.payload));
                        }
                        continue;
                    }
                    if frame.kind != Kind::Data {
                        continue;
                    }
                    let request: Value = serde_json::from_slice(&frame.payload)?;
                    #[cfg(test)]
                    doc.record_request(&frame.payload);
                    agent_menu::record(
                        request["method"].as_str().unwrap_or_default(),
                        &request["params"],
                        (request["method"] == "terminal.attach").then(|| {
                            let id = request["params"]["terminal"].as_str().unwrap_or("t1");
                            namespace
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .iter()
                                .any(|known| known == id)
                        }),
                    );
                    let mut channel = None;
                    let terminal = |id: &str| {
                        let mut t = json!({"address":id,"labels":doc.labels(id),"argv":["sh"],"cwd":"/tmp","state":"live","created_ms":1,"pid":100,"screen":"","cols":sizes.of(id).0,"rows":sizes.of(id).1});
                        #[cfg(test)]
                        {
                            t["pid"] = json!(faults.pid(id));
                        }
                        if qa_statuses()
                            && let Some(status) = qa_status(id)
                        {
                            t["status"] = status;
                        }
                        viewers.describe_into(id, &mut t);
                        #[cfg(test)]
                        doc.dress(id, &mut t);
                        t
                    };
                    if request["method"] == "terminal.put" {
                        let bytes = STANDARD
                            .decode(request["params"]["data"].as_str().unwrap_or_default())?;
                        let (index, reply) = probe.reply(&request, &bytes);
                        #[cfg(all(target_os = "ios", target_abi = "sim"))]
                        record_put(&request, bytes.len());
                        match reply {
                            Some(reply) => {
                                send_put_reply(&mut server, &request, reply)?;
                                #[cfg(test)]
                                probe
                                    .replies_written
                                    .fetch_add(1, std::sync::atomic::Ordering::Release);
                            }
                            None => {
                                pending.insert(index, request);
                            }
                        }
                        continue;
                    }
                    let method = request["method"].as_str().unwrap_or_default();
                    #[cfg(test)]
                    if let Some(error) = faults.refusal(method, &request["params"]) {
                        let reply = json!({"jsonrpc":"2.0","id":request["id"],"error":error});
                        server.write_all(&encode(0, Kind::Data, reply.to_string().as_bytes())?)?;
                        continue;
                    }
                    #[cfg(test)]
                    if method == "doc.get" && doc.defer_doc_get() {
                        pending_doc = Some(request.clone());
                        continue;
                    }
                    let answer = if method == "terminal.get" {
                        let id = request["params"]["terminal"].as_str().unwrap_or_default();
                        let live = namespace
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .iter()
                            .any(|known| known == id);
                        match doc.get(id, live.then(|| terminal(id))) {
                            Some(answer) => Some(answer),
                            // A get the test leaves unanswered (`Get::Silent`).
                            None => continue,
                        }
                    } else if method == "terminal.attach"
                        && let Some(refusal) = viewers.refusal(&request["params"])
                    {
                        Some(Err(refusal))
                    } else {
                        doc.call(method, &request["params"])
                    };
                    if let Some(answer) = answer {
                        let reply = match answer {
                            Ok(result) => {
                                json!({"jsonrpc":"2.0","id":request["id"],"result":result})
                            }
                            Err(error) => json!({"jsonrpc":"2.0","id":request["id"],"error":error}),
                        };
                        server.write_all(&encode(0, Kind::Data, reply.to_string().as_bytes())?)?;
                        continue;
                    }
                    let result = match request["method"].as_str() {
                        Some("terminal.list") => {
                            let ids = namespace
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            let mut listed = ids.iter().map(|id| terminal(id)).collect::<Vec<_>>();
                            if request["params"]["all"] == json!(true) {
                                listed.extend(doc.finished());
                            }
                            json!({"terminals": listed})
                        }
                        Some("terminal.run") => {
                            let mut ids = namespace
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            let mut next = 1;
                            while ids.contains(&format!("t{next}")) {
                                next += 1;
                            }
                            let id = probe
                                .spawn_address
                                .clone()
                                .unwrap_or_else(|| format!("t{next}"));
                            ids.push(id.clone());
                            doc.record_labels(&id, &request["params"]["labels"]);
                            #[cfg(test)]
                            doc.record_run(&id, &request["params"]);
                            terminal(&id)
                        }
                        Some("terminal.kill") => {
                            let id = request["params"]["terminal"]
                                .as_str()
                                .ok_or(crate::Error::CoreState)?;
                            namespace
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .retain(|address| address != id);
                            #[cfg(test)]
                            let _ = send.send((0, frame.payload.clone()));
                            let mut result = terminal(id);
                            result["state"] = json!("finished");
                            result
                        }
                        Some("terminal.attach") => {
                            let id = request["params"]["terminal"].as_str().unwrap_or("t1");
                            if !namespace
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .iter()
                                .any(|known| known == id)
                            {
                                return Err(crate::Error::CoreState.into());
                            }
                            let number = next_channel;
                            next_channel += 1;
                            channels.insert(number, id.to_owned());
                            let side = |name: &str| {
                                let cells = request["params"][name].as_u64().unwrap_or(0);
                                u16::try_from(cells).unwrap_or(u16::MAX)
                            };
                            if request["params"]["observe"] != json!(true) {
                                sizes.ask(id, (side("cols"), side("rows")), true);
                            }
                            #[cfg(test)]
                            probe
                                .attached
                                .fetch_add(1, std::sync::atomic::Ordering::Release);
                            channel = Some(number);
                            viewers.attach(connection, number, &request["params"]);
                            let mut t = terminal(id);
                            // An observer is told the size the list says too.
                            if !viewers.tracks_sizes()
                                && request["params"]["observe"] != json!(true)
                            {
                                t["cols"] = request["params"]["cols"].clone();
                                t["rows"] = request["params"]["rows"].clone();
                            }
                            json!({"channel":number,"terminal":t})
                        }
                        Some("events.subscribe") => {
                            let number = next_channel;
                            next_channel += 1;
                            subscriptions.insert(number);
                            seen = doc.event_count();
                            let ids = namespace
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            json!({"channel":number,"seq":0,"terminals":ids.iter().map(|id|terminal(id)).collect::<Vec<_>>()})
                        }
                        _ => json!({}),
                    };
                    // Record the attach before the reply: the client may read
                    // the record as soon as its call returns.
                    let paint = channel.and_then(|channel| {
                        let terminal = channels.get(&channel)?;
                        Some((channel, history.attach(terminal, &request["params"])?))
                    });
                    let reply = json!({"jsonrpc":"2.0","id":request["id"],"result":result});
                    server.write_all(&encode(0, Kind::Data, reply.to_string().as_bytes())?)?;
                    if channel.is_some() {
                        viewers.wait_to_paint();
                    }
                    if let Some((channel, pieces)) = paint {
                        for piece in pieces {
                            std::thread::sleep(history.pause());
                            server.write_all(&encode(channel, Kind::Data, &piece)?)?;
                        }
                    } else if let Some(channel) = channel {
                        let sh1_152 = cfg!(target_abi = "sim")
                            && std::env::var_os("YEBISU_SH1_152_CASE").is_some();
                        let modes = format!(
                            "{}{}",
                            if report_all { "\x1b[>11u" } else { "" },
                            if probe.bracketed || sh1_152 {
                                "\x1b[?2004h"
                            } else {
                                ""
                            }
                        );
                        // L66: the link fixture, only with YEBISU_URL_TAP_QA.
                        let links = if crate::terminal_links::qa::enabled() {
                            let cols = request["params"]["cols"].as_u64().unwrap_or(80);
                            crate::terminal_links::qa::herdr2_output(
                                u16::try_from(cols).unwrap_or(80),
                            )
                        } else {
                            String::new()
                        };
                        let asked =
                            viewers.modes(channels.get(&channel).map_or("", String::as_str));
                        let glyphs = glyph_qa::launch_output();
                        let output = format!(
                            "{modes}{asked}\x1b[2J\x1b[H\x1b[38;2;136;192;208myebisu P9 Herdr 2\r\nprivate core wire peer · {} · pane {channel}\r\n日本語 IME · Split · Detach / Reattach\x1b[0m{links}{glyphs}\r\n$ ",
                            channels
                                .get(&channel)
                                .map(String::as_str)
                                .unwrap_or("unknown")
                        );
                        #[cfg(test)]
                        let output = channels
                            .get(&channel)
                            .and_then(|terminal| faults.paint(terminal))
                            .unwrap_or(output);
                        server.write_all(&encode(channel, Kind::Data, output.as_bytes())?)?;
                    }
                }
            })();
            if let Err(e) = result {
                eprintln!("private core peer ended: {e}");
            }
        });
        #[cfg(test)]
        let client = transport::Guarded::new(client, gate.unwrap_or_default());
        Ok((crate::core::clipboard::over(client)?, receive))
    }
}
#[cfg(all(target_os = "ios", target_abi = "sim"))]
pub(crate) fn connect() -> crate::Result<CoreBackend> {
    static HOST: std::sync::OnceLock<Host> = std::sync::OnceLock::new();
    HOST.get_or_init(Host::default)
        .recorded(false)
        .map(|(backend, _)| backend)
}

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
struct OfflinePeer {
    host: Host,
    probe: paste::Probe,
}
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
fn offline_peers() -> &'static [OfflinePeer; 2] {
    static PEERS: std::sync::OnceLock<[OfflinePeer; 2]> = std::sync::OnceLock::new();
    PEERS.get_or_init(|| {
        std::array::from_fn(|_| {
            let host = Host::default();
            if let Ok(value) =
                serde_json::from_str(include_str!("../fixtures/herdr-app/two-spaces.json"))
            {
                host.doc.set_qa_doc(value);
            }
            *host
                .terminals
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                vec!["t1".into(), "t2".into(), "t30".into()];
            OfflinePeer {
                host,
                probe: paste::Probe::default(),
            }
        })
    })
}
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn connect_offline_qa(host: &str) -> crate::Result<CoreBackend> {
    let index = crate::offline_doc_qa::host_index(host).ok_or(crate::Error::CoreState)?;
    let peer = &offline_peers()[index];
    peer.host
        .with_paste(false, peer.probe.clone())
        .map(|(backend, _)| backend)
}
#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
pub(crate) fn offline_qa_receipts() -> Value {
    let peers = offline_peers();
    let receipts = peers
        .iter()
        .map(|peer| peer.probe.lock().inputs.clone())
        .collect::<Vec<_>>();
    crate::offline_doc_qa::receipt_value(&receipts)
}

fn send_put_reply(
    server: &mut UnixStream,
    request: &Value,
    receipt: Value,
) -> Result<(), Box<dyn std::error::Error>> {
    let reply = if let Some(error) = receipt.get("error") {
        json!({"jsonrpc":"2.0","id":request["id"],"error":error})
    } else {
        json!({"jsonrpc":"2.0","id":request["id"],"result":receipt})
    };
    server.write_all(&encode(0, Kind::Data, reply.to_string().as_bytes())?)?;
    Ok(())
}
#[cfg(all(target_os = "ios", target_abi = "sim"))]
fn record_put(request: &Value, decoded: usize) {
    if let Some(home) = std::env::var_os("HOME") {
        let path = std::path::PathBuf::from(home).join("Documents/p9-core-wire.jsonl");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = crate::observation::write_jsonl_line(
                &mut file,
                &json!({"method":"terminal.put","terminal":request["params"]["terminal"],"name":request["params"]["name"],"decoded":decoded}),
            );
        }
    }
}
#[cfg(test)]
pub(crate) fn controlled(
    probe: paste::Probe,
    control: transport::Control,
) -> crate::Result<(CoreBackend, Receipts)> {
    Host::default().with_transport(false, probe, Some(control))
}

#[cfg(test)]
pub(crate) fn named(
    mut probe: paste::Probe,
    address: &str,
) -> crate::Result<(CoreBackend, Receipts)> {
    probe.spawn_address = Some(address.to_owned());
    let host = Host {
        terminals: Arc::new(Mutex::new(Vec::new())),
        doc: doc::Store::default(),
        history: history::Store::default(),
        viewers: viewers::Viewers::default(),
        sizes: sizes::Store::default(),
        core_id: CORE_ID.into(),
        faults: faults::Faults::default(),
    };
    host.with_paste(false, probe)
}
#[cfg(test)]
impl Host {
    /// A core no other test has: what a test's connection leaves unsent
    /// (`herdr_doc_sync.rs`) goes to no other one of the same host name.
    pub(crate) fn own() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self::with_core_id(&format!("own-core-{n}"))
    }

    /// A core that calls itself `id`.
    pub(crate) fn with_core_id(id: &str) -> Self {
        Self {
            core_id: id.to_owned(),
            ..Self::default()
        }
    }

    /// `recorded`, over a transport `control` can hold.
    #[cfg(not(target_os = "ios"))]
    pub(crate) fn controlled(
        &self,
        control: transport::Control,
    ) -> crate::Result<(CoreBackend, Receipts)> {
        self.with_transport(false, paste::Probe::default(), Some(control))
    }

    /// The opt-in server-history fixture (`core_mock/history.rs`).
    pub(crate) fn history(&self) -> &history::Store {
        &self.history
    }

    /// Who attached, resized and detached, and what each terminal is.
    pub(crate) fn viewers(&self) -> &viewers::Viewers {
        &self.viewers
    }

    /// The terminals' sizes and who asked for them (`core_mock/sizes.rs`).
    pub(crate) fn sizes(&self) -> &sizes::Store {
        &self.sizes
    }

    pub(crate) fn faults(&self) -> &faults::Faults {
        &self.faults
    }

    /// The host's documents, for tests to change and read.
    pub(crate) fn doc(&self) -> &doc::Store {
        &self.doc
    }

    /// The live terminals are `addresses` from now on.
    pub(crate) fn set_live(&self, addresses: &[&str]) {
        *self
            .terminals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = addresses
            .iter()
            .map(|address| (*address).to_owned())
            .collect();
    }

    /// `address` ends for `reason`: no longer live, listed as finished.
    pub(crate) fn end(&self, address: &str, reason: &str) {
        self.terminals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|known| known != address);
        self.doc.finish(address, reason);
    }
}
