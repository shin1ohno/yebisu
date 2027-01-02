//! A herdr-core: terminals that stream their raw output, and documents. The
//! app draws the terminals and keeps tabs, panes and focus itself, so this
//! host has no shared focus and no popup.
use super::{
    Shared,
    arrange::{Agent, Greeting, State},
    chord,
    decode::{Decoder, Input},
    host::{Daemon, Link, LinkId, Slow},
    orders::{Orders, image, size},
    pane::Pane,
    shell::IMAGE_PATH,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde_json::{Map, Value, json};
use sheprd_core_client::{
    Method,
    frame::{HEADER, Kind, MAX_PAYLOAD, encode},
    hello::{GENERATION, MIN_VERSION},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::{self, BufRead, BufReader, Read},
    os::unix::net::UnixStream,
    time::Instant,
};
use yebisu_check::{catalog::Act, event::Spot};

mod acts;
mod docs;
use docs::Docs;

/// Unread bytes herdr-core allows a viewer.
const CREDIT: usize = 256 << 10;
/// The largest piece of output in one frame.
const PIECE: usize = 16 << 10;
/// A program waits while a viewer is this far behind.
const BEHIND: usize = 256 << 10;
/// What an act prints or a typed line brings at once has no such rest, so a
/// viewer that reads nothing of it loses its link here. An attach brings less.
const TOO_FAR: usize = 8 << 20;
/// The longest hello line.
const MAX_HELLO: u64 = 64 << 10;

pub(super) enum Mail {
    Hello(Vec<u8>),
    Frame {
        channel: u32,
        kind: Kind,
        payload: Vec<u8>,
    },
    Unreadable(Vec<u8>),
}

/// A terminal a viewer attached to. It stays after its end, so input that
/// comes too late is still named.
struct Channel {
    terminal: String,
    decoder: Decoder,
    open: bool,
    observe: bool,
    credit: usize,
    /// Output the viewer has no credit for yet.
    queued: VecDeque<u8>,
}

struct Seat {
    link: Link,
    channels: BTreeMap<u32, Channel>,
    subscriptions: BTreeSet<u32>,
    next: u32,
    broken: bool,
    /// The host hung up. The seat stays until its reader ends, so input that
    /// was on its way is still recorded under its terminal's name.
    dropped: bool,
}

struct Command {
    link: LinkId,
    request: Value,
}

struct Terminal {
    address: String,
    pane: Pane,
    labels: Value,
    pid: u32,
    /// The agent that runs in it, and what it last reported.
    agent: Option<(Agent, State)>,
    /// Why it ended.
    ended: Option<&'static str>,
}

/// The terminals a host starts with.
const FIRST: [&str; 2] = ["p1", "p2"];

/// A refusal's kind.
type Refusal = &'static str;

pub(super) struct Herdr2 {
    orders: Orders<Command>,
    seats: Vec<Seat>,
    terminals: Vec<Terminal>,
    docs: Docs,
    /// The terminal the app last focused or typed into.
    front: String,
    events: u64,
    shared: Shared,
}

impl Seat {
    fn write(&mut self, channel: u32, kind: Kind, payload: &[u8]) {
        if self.broken {
            return;
        }
        let written = encode(channel, kind, payload)
            .map_err(|error| io::Error::other(error.to_string()))
            .and_then(|bytes| self.link.write(&bytes));
        if written.is_err() {
            self.broken = true;
            // The reader ends with the socket, and `gone` takes the seat.
            self.link.close();
        }
    }

    fn hang_up(&mut self) {
        (self.broken, self.dropped) = (true, true);
        for channel in self.channels.values_mut() {
            channel.open = false;
            channel.queued.clear();
        }
        self.link.close();
    }

    /// Sends what the viewer has credit for.
    fn pump(&mut self) {
        let mut pieces = Vec::new();
        for (number, channel) in &mut self.channels {
            while channel.open && channel.credit > 0 && !channel.queued.is_empty() {
                let count = channel.queued.len().min(channel.credit).min(PIECE);
                channel.credit -= count;
                pieces.push((*number, channel.queued.drain(..count).collect::<Vec<u8>>()));
            }
        }
        for (number, piece) in pieces {
            self.write(number, Kind::Data, &piece);
        }
    }
}

impl Herdr2 {
    pub(super) fn new(host: &'static str, shared: Shared) -> Self {
        shared.set_changed(false);
        let mut core = Self {
            orders: Orders::new(host),
            seats: Vec::new(),
            terminals: Vec::new(),
            docs: Docs::new(&FIRST, 1),
            front: FIRST[0].to_owned(),
            events: 0,
            shared,
        };
        core.open_terminal(&json!({}), &Greeting::default());
        core.open_terminal(&json!({}), &Greeting::default());
        core
    }

    fn open_terminal(&mut self, labels: &Value, greeting: &Greeting) -> String {
        let number = self.terminals.len() + 1;
        let address = format!("p{number}");
        let name = format!("{}/{address}", self.orders.host);
        self.terminals.push(Terminal {
            address: address.clone(),
            pane: Pane::new(&name, 80, 24, greeting),
            labels: if labels.is_object() {
                labels.clone()
            } else {
                json!({})
            },
            pid: 100 + 10 * number as u32,
            agent: None,
            ended: None,
        });
        address
    }

    fn live(&mut self, address: &str) -> Result<&mut Terminal, Refusal> {
        let found = self.terminals.iter_mut().find(|t| t.address == address);
        match found {
            None => Err("not_found"),
            Some(terminal) if terminal.ended.is_some() => Err("finished"),
            Some(terminal) => Ok(terminal),
        }
    }

    /// Output of `address` goes to every viewer attached to it.
    fn output(&mut self, address: &str, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let terminals = self.terminals.iter();
        let reporting = terminals.filter(|terminal| terminal.pane.screen.reports_keys());
        self.shared
            .set_reports(reporting.map(|terminal| terminal.address.clone()).collect());
        for seat in &mut self.seats {
            for channel in seat.channels.values_mut() {
                if channel.open && channel.terminal == address {
                    channel.queued.extend(bytes);
                }
            }
            seat.pump();
            let mut channels = seat.channels.values();
            if channels.any(|channel| channel.queued.len() > TOO_FAR) {
                self.orders.did("gave a viewer up");
                seat.hang_up();
                let link = seat.link.id;
                self.orders.forget(|command| command.link != link);
            }
        }
    }

    /// Ends a terminal: its viewers get the rest of its output and the reason.
    fn end(&mut self, address: &str, reason: &'static str) {
        let Ok(terminal) = self.live(address) else {
            return;
        };
        terminal.ended = Some(reason);
        self.shared.set_changed(true);
        let close = json!({"reason": reason, "exit_code": 0}).to_string();
        for seat in &mut self.seats {
            let mut last = Vec::new();
            for (number, channel) in &mut seat.channels {
                if channel.open && channel.terminal == address {
                    channel.open = false;
                    last.push((*number, std::mem::take(&mut channel.queued)));
                }
            }
            for (number, rest) in last {
                seat.write(number, Kind::Data, &Vec::from(rest));
                seat.write(number, Kind::Close, close.as_bytes());
            }
        }
        self.tell(
            "finished",
            Some(address),
            &json!({"exit_code": 0, "reason": reason}),
        );
    }

    /// Tells every subscriber what changed.
    fn tell(&mut self, kind: &str, terminal: Option<&str>, data: &Value) {
        self.events += 1;
        let mut params = json!({"seq": self.events, "type": kind, "data": data});
        if let Some(terminal) = terminal {
            params["terminal"] = json!(terminal);
        }
        let line = json!({"jsonrpc": "2.0", "method": "event", "params": params});
        let line = format!("{line}\n");
        for seat in &mut self.seats {
            for channel in seat.subscriptions.clone() {
                seat.write(channel, Kind::Data, line.as_bytes());
            }
        }
    }

    fn call(&mut self, link: LinkId, method: &str, params: &Value) -> Result<Value, Refusal> {
        let address = params["terminal"].as_str().unwrap_or_default();
        let name = params["name"].as_str().unwrap_or_default();
        match method {
            "terminal.list" => {
                let all = params["all"] == true;
                let shown = self.terminals.iter().filter(|t| all || t.ended.is_none());
                Ok(json!({"terminals": shown.map(record).collect::<Vec<_>>()}))
            }
            "terminal.get" => {
                let found = self.terminals.iter().find(|t| t.address == address);
                found.map(record).ok_or("not_found")
            }
            "doc.get" => Ok(self.docs.get(name)),
            "doc.set" => {
                let version = params["version"].as_u64().unwrap_or(0);
                let version = self.docs.set(name, &params["value"], version)?;
                self.tell("doc", None, &json!({"name": name, "version": version}));
                Ok(json!({"version": version}))
            }
            "events.subscribe" => {
                let seq = self.events;
                let live = self.terminals.iter().filter(|t| t.ended.is_none());
                let live: Vec<Value> = live.map(record).collect();
                let seat = self.seat(link).ok_or("lost")?;
                let channel = seat.next;
                seat.next += 1;
                seat.subscriptions.insert(channel);
                Ok(json!({"channel": channel, "seq": seq, "terminals": live}))
            }
            "terminal.run" => {
                let address = self.open_terminal(&params["labels"], &Greeting::default());
                let created = record(self.live(&address)?);
                self.tell("created", Some(&address), &created);
                Ok(created)
            }
            "terminal.kill" => {
                self.live(address)?;
                self.end(address, "killed");
                let found = self.terminals.iter().find(|t| t.address == address);
                found.map(record).ok_or("not_found")
            }
            "terminal.put" => {
                self.live(address)?;
                let data = params["data"].as_str().unwrap_or_default();
                let bytes = STANDARD.decode(data).map_err(|_| "invalid_params")?;
                Ok(json!({"path": IMAGE_PATH, "bytes": bytes.len()}))
            }
            "terminal.attach" => {
                let side = |key: &str| {
                    let value = params[key].as_u64().filter(|value| *value > 0);
                    value.and_then(|value| u16::try_from(value).ok())
                };
                let (cols, rows) = side("cols").zip(side("rows")).ok_or("invalid_params")?;
                let observe = params["observe"] == true;
                let history = params["history"].as_u64().unwrap_or(0);
                let terminal = self.live(address)?;
                let drawn = if observe {
                    Vec::new()
                } else {
                    terminal.pane.resize(cols, rows)
                };
                let screen = &terminal.pane.screen;
                let paint = screen.paint(usize::try_from(history).unwrap_or(usize::MAX));
                let shown = record(terminal);
                self.output(address, &drawn);
                let seat = self.seat(link).ok_or("lost")?;
                let number = seat.next;
                seat.next += 1;
                seat.channels.insert(
                    number,
                    Channel {
                        terminal: address.to_owned(),
                        decoder: Decoder::default(),
                        open: true,
                        observe,
                        credit: CREDIT,
                        // `answer` sends it behind the reply.
                        queued: paint.into(),
                    },
                );
                Ok(json!({"channel": number, "terminal": shown}))
            }
            _ => Err("method_not_found"),
        }
    }

    fn seat(&mut self, link: LinkId) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|seat| seat.link.id == link)
    }

    fn answer(&mut self, link: LinkId, request: &Value, command: bool) {
        let method = request["method"].as_str().unwrap_or_default();
        // A refused attach would end the whole session, which is no answer
        // to a command.
        let refusable = command && method != "terminal.attach";
        let refused = (refusable && self.orders.refuses()).then_some("refused");
        if refused.is_some() {
            self.orders.did(&format!("refused {method}"));
        }
        let result = match refused {
            Some(refused) => Err(refused),
            None => self.call(link, method, &request["params"]),
        };
        let mut reply = json!({"jsonrpc": "2.0", "id": request["id"]});
        match result {
            Ok(result) => reply["result"] = result,
            Err(kind) => {
                let message = if kind == "refused" {
                    "the practice host refused this command"
                } else {
                    kind
                };
                reply["error"] =
                    json!({"code": -32000, "message": message, "data": {"kind": kind}});
            }
        }
        // What the app reads or stores by itself is no command.
        if refused.is_none() && command && method != Method::TerminalPut.as_str() {
            let did = if reply["error"].is_null() {
                "answered"
            } else {
                "refused"
            };
            self.orders.did(&format!("{did} {method}"));
        }
        if let Some(seat) = self.seat(link) {
            seat.write(0, Kind::Data, reply.to_string().as_bytes());
            seat.pump();
        }
    }

    /// Whether the connection still stands. What arrives after its end was
    /// sent before: it is recorded, and nothing comes of it.
    fn connected(&self, link: LinkId) -> bool {
        let mut seats = self.seats.iter();
        seats.any(|seat| seat.link.id == link && !seat.dropped)
    }

    fn request(&mut self, link: LinkId, payload: &[u8]) {
        let Ok(request) = serde_json::from_slice::<Value>(payload) else {
            return self.unreadable(link, payload);
        };
        let method = request["method"].as_str().unwrap_or_default();
        let params = &request["params"];
        let terminal = params["terminal"].as_str().map(str::to_owned);
        // The app reads these on its own, every second or so; they are no
        // command of the user and would bury the commands in the record.
        const READS: [Method; 4] = [
            Method::DocGet,
            Method::EventsSubscribe,
            Method::TerminalGet,
            Method::TerminalList,
        ];
        if READS.iter().any(|read| read.as_str() == method) {
            return self.answer(link, &request, false);
        }
        if method == Method::TerminalPut.as_str() {
            // An image is input. Its path follows as a paste.
            let data = params["data"].as_str().unwrap_or_default();
            let bytes = STANDARD.decode(data).unwrap_or_default();
            let pane = terminal.unwrap_or_default();
            self.orders.received(link, &pane, image(&bytes), None);
        } else {
            let target = terminal.or_else(|| params["name"].as_str().map(str::to_owned));
            self.orders.asked(method, target, arguments(params));
        }
        if self.connected(link) {
            // Noted before its turn comes: it may wait longer than its gesture
            // lasts, and the next one must not find what it does.
            const CHANGES: [Method; 3] =
                [Method::DocSet, Method::TerminalKill, Method::TerminalRun];
            if CHANGES.iter().any(|change| change.as_str() == method) {
                self.shared.set_changed(true);
            }
            let upload = method == Method::TerminalPut.as_str();
            let command = Command { link, request };
            if upload {
                self.orders.queue_upload(command);
            } else {
                self.orders.queue(command);
            }
        }
    }

    /// herdr-core hangs up on what it cannot read.
    fn unreadable(&mut self, link: LinkId, bytes: &[u8]) {
        self.orders.received(link, "wire", chord::raw(bytes), None);
        if let Some(seat) = self.seat(link) {
            seat.hang_up();
        }
        self.orders.forget(|command| command.link != link);
    }

    fn typed(&mut self, link: LinkId, number: u32, bytes: &[u8]) {
        let Self {
            seats, terminals, ..
        } = self;
        let seat = seats.iter_mut().find(|seat| seat.link.id == link);
        let Some(channel) = seat.and_then(|seat| seat.channels.get_mut(&number)) else {
            // No such terminal: recorded under the channel's number.
            let mut decoder = Decoder::default();
            let found = decoder.feed(bytes, false);
            for (what, bytes) in found.into_iter().chain(decoder.finish()) {
                let pane = format!("channel-{number}");
                self.orders.received(link, &pane, what, Some(&bytes));
            }
            return;
        };
        let address = channel.terminal.clone();
        let runs = channel.open && !channel.observe;
        let terminal = terminals.iter().find(|t| t.address == address);
        let now = Instant::now();
        let reports = terminal.is_some_and(|t| t.pane.screen.reads_reports(now));
        for (what, bytes) in channel.decoder.feed(bytes, reports) {
            self.orders
                .received(link, &address, what.clone(), Some(&bytes));
            if runs && let Ok(terminal) = self.live(&address) {
                let printed = terminal.pane.input(&what, Some(&bytes));
                self.output(&address, &printed);
            }
        }
        if runs {
            self.front = address;
        }
    }

    /// A paste that lost its end is recorded when its terminal goes.
    fn finish_input(&self, link: LinkId, terminal: &str, rest: Option<Input>) {
        if let Some((what, bytes)) = rest {
            self.orders.received(link, terminal, what, Some(&bytes));
        }
    }

    fn hello(&mut self, link: LinkId, line: &[u8]) {
        let args = Map::from_iter([("link".to_owned(), link.into())]);
        self.orders.asked("attach", None, args);
        let incompatible = self.orders.incompatible;
        let methods: Vec<&str> = Method::ALL.iter().map(|method| method.as_str()).collect();
        let id = serde_json::from_slice::<Value>(line).map(|hello| hello["id"].clone());
        let Ok(id) = id else {
            return self.unreadable(link, line);
        };
        let reply = json!({"jsonrpc": "2.0", "id": id, "result": {
            "generation": GENERATION + u32::from(incompatible),
            "version": MIN_VERSION,
            "framed": true,
            "features": [],
            "core": {"id": format!("practice-{}", self.orders.host), "name": self.orders.host},
            "methods": methods,
        }});
        if let Some(seat) = self.seat(link)
            && seat.link.write(format!("{reply}\n").as_bytes()).is_err()
        {
            seat.broken = true;
            seat.link.close();
        }
    }

    /// Whether the app shows `address`, as far as the core knows.
    fn is_shown(&self, address: &str) -> bool {
        let mut channels = self.seats.iter().flat_map(|seat| seat.channels.values());
        channels.any(|channel| channel.open && channel.terminal == address)
    }

    /// Says where the texts to be selected lie on the painted grid. The app
    /// itself lays the panes of a tab out, by the document and with a line
    /// between two of them, so the place is right while they share the screen.
    fn tell_blocks(&mut self) {
        for index in 0..self.terminals.len() {
            let address = self.terminals[index].address.clone();
            if !self.is_shown(&address) {
                continue;
            }
            let Some((row, column, columns)) = self.terminals[index].pane.moved_block() else {
                continue;
            };
            let sizes = |address: &str| {
                let shown = self.is_shown(address);
                let found = self.terminals.iter().find(|t| t.address == address);
                let screen = &found.filter(|_| shown)?.pane.screen;
                Some((screen.cols(), screen.rows()))
            };
            let (x, y) = self.docs.place(&address, &sizes).unwrap_or_default();
            let text = self.terminals[index].pane.block_text();
            self.orders.block(Spot {
                pane: address,
                row: y + row,
                column: x + column,
                columns,
                text,
            });
        }
    }

    /// Whether a viewer of `address` is too far behind for more output.
    fn behind(&self, address: &str) -> bool {
        let channels = self.seats.iter().flat_map(|seat| seat.channels.values());
        channels
            .filter(|channel| channel.open && channel.terminal == address)
            .any(|channel| channel.queued.len() > BEHIND)
    }
}

/// A terminal as herdr-core lists it.
fn record(terminal: &Terminal) -> Value {
    let program = terminal.pane.program();
    let screen = &terminal.pane.screen;
    let mut record = json!({
        "address": terminal.address, "labels": terminal.labels, "argv": ["zsh"],
        "cwd": "/practice", "keep": true, "created_ms": 1,
        "cols": screen.cols(), "rows": screen.rows(),
    });
    match terminal.ended {
        Some(reason) => {
            record["state"] = json!("finished");
            record["reason"] = json!(reason);
            record["exit_code"] = json!(0);
        }
        None => {
            record["state"] = json!("live");
            record["pid"] = json!(terminal.pid);
            let pid = terminal.pid + u32::from(program != "zsh");
            record["foreground"] =
                json!({"argv": [program], "cwd": "/practice", "name": program, "pid": pid});
            if let Some((agent, state)) = &terminal.agent {
                record["status"] = status(agent, *state);
            }
        }
    }
    record
}

/// What an agent reports about itself (OSC 7501).
fn status(agent: &Agent, state: State) -> Value {
    let mut status = json!({"app": agent.kind, "state": state.name(), "title": agent.name});
    if state == State::Blocked {
        status["kind"] = json!("question");
    }
    status
}

/// What the record keeps of a command besides its target.
fn arguments(params: &Value) -> Map<String, Value> {
    let names = [
        ("cols", "columns"),
        ("history", "history"),
        ("rows", "rows"),
    ];
    names
        .into_iter()
        .filter_map(|(key, name)| {
            let value = params.get(key).filter(|value| !value.is_null())?;
            Some((name.to_owned(), value.clone()))
        })
        .collect()
}

impl Daemon for Herdr2 {
    type Message = Mail;

    fn read(first: bool, stream: &mut BufReader<UnixStream>) -> io::Result<Mail> {
        if first {
            let mut line = Vec::new();
            stream.take(MAX_HELLO).read_until(b'\n', &mut line)?;
            if line.is_empty() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            return Ok(Mail::Hello(line));
        }
        let mut header = [0; HEADER];
        stream.read_exact(&mut header)?;
        let [a, b, c, d, kind, e, f, g, h] = header;
        let length = u32::from_le_bytes([e, f, g, h]) as usize;
        let (Ok(kind), true) = (Kind::try_from(kind), length <= MAX_PAYLOAD) else {
            return Ok(Mail::Unreadable(header.to_vec()));
        };
        let mut payload = vec![0; length];
        stream.read_exact(&mut payload)?;
        Ok(Mail::Frame {
            channel: u32::from_le_bytes([a, b, c, d]),
            kind,
            payload,
        })
    }

    fn dialed(&mut self, link: Link) -> Option<Slow> {
        let taken = self.orders.dialed();
        if taken.is_some() {
            self.seats.push(Seat {
                link,
                channels: BTreeMap::new(),
                subscriptions: BTreeSet::new(),
                next: 1,
                broken: false,
                dropped: false,
            });
        }
        taken
    }

    fn message(&mut self, link: LinkId, message: Mail) {
        let (number, kind, payload) = match message {
            Mail::Hello(line) => return self.hello(link, &line),
            Mail::Unreadable(bytes) => return self.unreadable(link, &bytes),
            Mail::Frame {
                channel,
                kind,
                payload,
            } => (channel, kind, payload),
        };
        match (number, kind) {
            (0, Kind::Data) => return self.request(link, &payload),
            (_, Kind::Data) => return self.typed(link, number, &payload),
            _ => {}
        }
        let Some(seat) = self.seat(link) else {
            return;
        };
        if kind == Kind::Close {
            seat.subscriptions.remove(&number);
        }
        let Some(channel) = seat.channels.get_mut(&number) else {
            // An event stream has credit and an end, and no size or focus.
            if !matches!(kind, Kind::Credit | Kind::Close) || number == 0 {
                self.unreadable(link, &payload);
            }
            return;
        };
        let address = channel.terminal.clone();
        let (open, observe) = (channel.open, channel.observe);
        match (kind, payload.as_slice()) {
            (Kind::Credit, [a, b, c, d]) => {
                channel.credit += u32::from_le_bytes([*a, *b, *c, *d]) as usize;
                seat.pump();
            }
            // The app's answer to an end that the host sent.
            (Kind::Close, _) if !open => {}
            (Kind::Close, _) => {
                channel.open = false;
                let rest = channel.decoder.finish();
                seat.write(number, Kind::Close, &[]);
                self.finish_input(link, &address, rest);
                self.orders.requested("terminal.detach", Some(address));
            }
            (Kind::Resize, [a, b, c, d]) => {
                let (cols, rows) = (u16::from_le_bytes([*a, *b]), u16::from_le_bytes([*c, *d]));
                let target = format!("{address} {cols}x{rows}");
                self.orders
                    .asked("terminal.resize", Some(target), size(cols, rows));
                if open
                    && !observe
                    && let Ok(terminal) = self.live(&address)
                {
                    let printed = terminal.pane.resize(cols, rows);
                    self.output(&address, &printed);
                }
            }
            (Kind::Focus, [focused]) => {
                if *focused == 0 {
                    self.orders.requested("terminal.blur", Some(address));
                } else {
                    self.orders
                        .requested("terminal.focus", Some(address.clone()));
                    if open {
                        self.front = address;
                    }
                }
            }
            (Kind::Facts, _) => self.orders.requested("terminal.facts", Some(address)),
            _ => self.unreadable(link, &payload),
        }
    }

    fn gone(&mut self, link: LinkId) {
        let index = self.seats.iter().position(|seat| seat.link.id == link);
        if let Some(index) = index {
            let mut seat = self.seats.remove(index);
            for channel in seat.channels.values_mut() {
                let rest = channel.decoder.finish();
                self.finish_input(link, &channel.terminal, rest);
            }
            if !seat.dropped {
                self.orders.requested("detach", None);
            }
        }
        self.orders.forget(|command| command.link != link);
    }

    fn act(&mut self, act: &Act) {
        self.perform(act);
    }

    fn due(&self) -> Option<Instant> {
        let programs = (self.terminals.iter())
            .filter(|terminal| terminal.ended.is_none() && !self.behind(&terminal.address))
            .filter_map(|terminal| terminal.pane.due());
        programs.chain(self.orders.due()).min()
    }

    fn tick(&mut self, now: Instant) {
        while let Some(Command { link, request }) = self.orders.next(now) {
            self.answer(link, &request, true);
        }
        for index in 0..self.terminals.len() {
            let address = self.terminals[index].address.clone();
            if self.terminals[index].ended.is_some() || self.behind(&address) {
                continue;
            }
            let pane = &mut self.terminals[index].pane;
            let printed = pane.step(now);
            let exited = pane.exited();
            self.output(&address, &printed);
            if exited {
                self.end(&address, "exited");
            }
        }
        self.tell_blocks();
    }
}

#[cfg(test)]
#[path = "herdr2_tests.rs"]
mod tests;
